//! Run offline with a separate ML-DSA-87 key per policy seat.
use postfiat_crypto_provider::{bytes_to_hex, signature};
use postfiat_node::policy::{Action, Statement};
use postfiat_types::validator_profile::{Approval, ACTIVE};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn sign(secret: &Path, statement: Statement, position: u16, member: &str) -> Result<Approval> {
    if statement.context() == policy::RENEWAL {
        return Err("automatic renewal must be refused by the policy device".into());
    }
    let bytes = statement.message(position, member)?;
    let key = statement.signing_key(position, member)?;
    let context = statement.context();
    let proof = signature::sign(ACTIVE, &Zeroizing::new(fs::read(secret)?), context, &bytes)?;
    signature::verify(ACTIVE, &key, context, &bytes, &proof)?;
    let journal = secret
        .canonicalize()?
        .parent()
        .ok_or("missing key directory")?
        .to_owned();
    let slot = match statement.action {
        Action::Release { .. } => format!("release-{}", statement.switch),
        Action::Execute { nonce, .. } => format!("policy-{nonce}"),
    };
    reserve(&journal, &format!("{}-{slot}", statement.genesis), &bytes)?;
    Ok(Approval {
        position,
        signature: bytes_to_hex(&proof),
    })
}

#[path = "policy/journal.rs"]
mod journal;
use journal::reserve;
#[path = "policy/request.rs"]
mod request;
use request::Request;

use aws_lc_rs::digest::{Context, SHA3_384};
use postfiat_node::{cobalt_authority, policy, verify_state, NodeOptions};
use postfiat_storage::NodeStore;
use postfiat_types::{
    validator_profile::ValidatorEpoch, Genesis, GovernanceActionBatch, GovernanceState,
};

fn hash_file(path: &str) -> Result<String> {
    let mut hasher = Context::new(&SHA3_384);
    let mut file = File::open(path)?;
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(bytes_to_hex(hasher.finish().as_ref()))
}

fn approvals(paths: &[&str]) -> Result<Vec<Approval>> {
    paths
        .iter()
        .map(|path| Ok(serde_json::from_reader(File::open(path)?)?))
        .collect()
}

struct Snapshot {
    genesis: Genesis,
    governance: GovernanceState,
    epoch: ValidatorEpoch,
    ledger: postfiat_types::LedgerState,
    height: u64,
    block: String,
}

impl Snapshot {
    fn read(path: &str) -> Result<Self> {
        let dir = Path::new(path);
        let report = verify_state(NodeOptions {
            data_dir: dir.to_path_buf(),
        })?;
        let store = NodeStore::try_new_read_only(dir)?;
        let tip = store.read_chain_tip()?;
        if !report.verified
            || report.block_log.tip_hash != tip.block_hash
            || report.block_log.state_root != tip.state_root
            || tip.height == 0
        {
            return Err("require an independently verified finalized snapshot".into());
        }
        let genesis = store.read_genesis()?;
        genesis.validate()?;
        let governance = store.read_governance()?;
        let epoch = cobalt_authority::effective_epoch(&genesis, &governance, tip.height)?;
        if epoch.scheme != ACTIVE {
            return Err("ML-DSA-87 required".into());
        }
        Ok(Self {
            genesis,
            governance,
            epoch,
            ledger: store.read_ledger()?,
            height: tip.height,
            block: tip.block_hash,
        })
    }

    fn for_decision(path: &str) -> Result<Self> {
        let mut tip = Self::read(path)?;
        let next = tip.height.checked_add(1).ok_or("height overflow")?;
        if cobalt_authority::release_height(&tip.genesis) == Some(next) {
            policy::project_tip(
                &tip.genesis,
                &mut tip.governance,
                &mut tip.ledger,
                next,
                &tip.block,
            );
        }
        Ok(tip)
    }

    fn release(
        &self,
        source: &str,
        binary: &str,
        operator: &str,
        timing: &str,
    ) -> Result<Statement> {
        let g = &self.genesis;
        let switch =
            cobalt_authority::release_height(g).ok_or("no release selected for this genesis")?;
        if switch <= self.height {
            return Err("ancestor must precede the switch".into());
        }
        Ok(Statement {
            chain: g.chain_id.clone(),
            genesis: postfiat_execution::genesis_hash(g),
            protocol: g.protocol_version,
            switch,
            epoch: self.epoch.number,
            policy_keys: policy::policy_digest(g, switch, &self.epoch)?,
            roster: bytes_to_hex(
                &self
                    .epoch
                    .digest(g.root_account_hash.ok_or("required chain hash")?)?,
            ),
            ancestor_height: self.height,
            ancestor: self.block.clone(),
            action: Action::Release {
                source: hash_file(source)?,
                binary: hash_file(binary)?,
                operator: hash_file(operator)?,
                timing: hash_file(timing)?,
            },
        })
    }

    fn decision(&self, file: &str, first: u64, last: u64, votes: &[&str]) -> Result<()> {
        let mut b: GovernanceActionBatch = serde_json::from_reader(File::open(file)?)?;
        let h = self.height.checked_add(1).ok_or("height overflow")?;
        let s = &self.governance;
        let anchor = s.policy_cutover.as_ref().map_or(&self.block, |c| &c.parent);
        let v = b.validator_decision_v2.get_or_insert_with(Default::default);
        if !v.approvals.is_empty() {
            return Err("supply unsigned terms and detached votes".into());
        }
        v.ancestor.clone_from(anchor);
        if v.route_action == Some(postfiat_types::RouteAction::Renew) {
            if votes.is_empty() {
                return Err("use route-renewer".into());
            }
        } else {
            v.nonce = s
                .profile_governance_nonce
                .checked_add(1)
                .ok_or("nonce overflow")?;
        }
        v.first = first;
        v.last = last;
        if let Some(account) = &mut b.root_approval {
            account.nonce = v.nonce;
        }
        let statement = policy::statement(&self.genesis, s, &b, h, &self.block)?;
        if votes.is_empty() {
            println!(
                "{}",
                serde_json::to_string(&Request {
                    statement,
                    payload: Some(policy::normalized(&b)),
                    hash: self.genesis.root_account_hash
                })?
            );
        } else {
            let assembled =
                policy::assemble(&self.genesis, s, b, h, &self.block, approvals(votes)?)?;
            let names = policy::check_decision(&self.genesis, s, &assembled, h, &self.block)?;
            eprintln!("Verified voters {}", serde_json::to_string(&names)?);
            println!("{}", serde_json::to_string(&assembled)?);
        }
        Ok(())
    }
}

fn main() -> Result<()> {
    postfiat_node::keyed_ledger::install_ledger_reader();
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    match args.as_slice() {
        [cmd @ ("release" | "check-release"), dir, source, binary, operator, timing, votes @ ..] => {
            if *cmd == "check-release" && votes.is_empty() {
                return Err("missing release signatures".into());
            }
            let snapshot = Snapshot::read(dir)?;
            let statement = snapshot.release(source, binary, operator, timing)?;
            if !votes.is_empty() {
                let names = statement.verify(&snapshot.epoch, &approvals(votes)?)?;
                eprintln!("Verified voters {}", serde_json::to_string(&names)?);
            }
            println!(
                "{}",
                serde_json::to_string(&Request {
                    statement,
                    payload: None,
                    hash: None
                })?
            );
        }
        ["decision", dir, batch, first, last, votes @ ..] => {
            Snapshot::for_decision(dir)?.decision(batch, first.parse()?, last.parse()?, votes)?;
        }

        ["inspect", dir] => {
            let snapshot = Snapshot::for_decision(dir)?;
            let ledger = &snapshot.ledger;
            let output = serde_json::json!({"height":snapshot.height,"block":snapshot.block,"governance":snapshot.governance,"ledger":ledger});
            println!("{}", serde_json::to_string(&output)?);
        }
        ["check", dir, batch] => {
            let snapshot = Snapshot::for_decision(dir)?;
            let b = serde_json::from_reader(File::open(batch)?)?;
            let names = policy::check_decision(
                &snapshot.genesis,
                &snapshot.governance,
                &b,
                snapshot.height.checked_add(1).ok_or("height overflow")?,
                &snapshot.block,
            )?;
            println!("{}", serde_json::to_string(&names)?);
        }
        ["keygen", secret] => {
            let key = signature::keygen(ACTIVE)?;
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(secret)?;
            file.write_all(&key.private_key)?;
            file.sync_all()?;
            println!("{}", bytes_to_hex(&key.public_key));
        }
        ["decode", path, pos, id] => {
            let request: Request = serde_json::from_reader(File::open(path)?)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&request.decode(pos.parse()?, id)?)?
            );
        }
        ["sign", secret, path, pos, id] => {
            let request: Request = serde_json::from_reader(File::open(path)?)?;
            eprintln!("{}", request.decode(pos.parse()?, id)?.meaning);
            let statement = request.statement;
            println!(
                "{}",
                serde_json::to_string(&sign(Path::new(secret), statement, pos.parse()?, id)?)?
            );
        }
        _ => return Err("See docs/runbooks/OPERATOR.md for policy-operator commands".into()),
    }
    Ok(())
}

#[test]
fn conflicting_windows_must_be_refused() {
    let dir = tempfile::tempdir().unwrap();
    reserve(dir.path(), "policy-1", b"first").unwrap();
    reserve(dir.path(), "policy-1", b"first").unwrap();
    assert!(reserve(dir.path(), "policy-1", b"shifted").is_err());
}
