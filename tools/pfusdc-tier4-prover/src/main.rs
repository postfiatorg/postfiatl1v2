use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use postfiat_pfusdc_proofs::{verify_checkpoint_witness_v1, verify_egress_witness_v1};
use postfiat_types::{
    vault_bridge_deposit_evidence_root, vault_bridge_deposit_id, vault_bridge_route_binding,
    PfUsdcCheckpointProofWitnessV1, PfUsdcEgressProgramInputV1, PfUsdcEgressProofWitnessV1,
    VaultBridgeDepositEvidence, VaultBridgeRouteProfileV1,
};
use sha2::Sha256;
use sha3::{Digest, Sha3_384};
use sp1_sdk::{Elf, HashableKey, ProveRequest, Prover, ProverClient, ProvingKey, SP1Stdin};

const EGRESS_ELF: Elf = Elf::Static(include_bytes!(
    "../../../programs/pfusdc-egress/elf/pfusdc-egress-program"
));

mod egress_audit;
mod egress_identity;
use egress_identity::EgressRelease;

#[derive(Debug, Parser)]
#[command(name = "pfusdc-tier4-prover")]
#[command(about = "Proof builder for the proof-native pfUSDC Tier-4 route")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Derive the immutable ELF hashes and SP1 program verifying keys.
    ProgramInfo {
        /// Optional JSON output path. The same document is always printed.
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Validate a route profile and derive its canonical hash and route binding.
    RouteProfileInfo {
        #[arg(long)]
        profile: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Validate one canonical vault-deposit evidence row and derive its IDs.
    DepositEvidenceInfo {
        #[arg(long)]
        evidence: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Run the bounded consensus/exit mutation matrix against a captured egress witness.
    EgressAudit(egress_audit::EgressAuditArgs),
    /// Execute or Groth16-prove a canonical PFTL egress witness.
    Egress {
        /// Frozen ELF for the selected verifier release. Default: embedded pfETH ELF.
        #[arg(long)]
        elf: Option<PathBuf>,
        /// Immutable program identity pinned by the destination verifier.
        #[arg(long, value_enum, default_value_t)]
        egress_release: EgressRelease,
        #[arg(long)]
        witness: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long)]
        prove: bool,
    },
    /// Execute or Groth16-prove a bounded PFTL checkpoint-only segment.
    Checkpoint {
        #[arg(long)]
        elf: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t)]
        egress_release: EgressRelease,
        #[arg(long)]
        witness: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long)]
        prove: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    sp1_sdk::utils::setup_logger();
    let args = Args::parse();
    match args.command {
        Command::ProgramInfo { output } => program_info(output).await,
        Command::RouteProfileInfo { profile, output } => route_profile_info(profile, output),
        Command::DepositEvidenceInfo { evidence, output } => {
            deposit_evidence_info(evidence, output)
        }
        Command::EgressAudit(audit) => egress_audit::audit(audit),
        Command::Egress {
            elf,
            egress_release,
            witness,
            output_dir,
            prove,
        } => prove_egress(elf, egress_release, witness, output_dir, prove).await,
        Command::Checkpoint {
            elf,
            egress_release,
            witness,
            output_dir,
            prove,
        } => prove_checkpoint(elf, egress_release, witness, output_dir, prove).await,
    }
}

fn deposit_evidence_info(evidence_path: PathBuf, output: Option<PathBuf>) -> Result<()> {
    let bytes = fs::read(&evidence_path)
        .with_context(|| format!("read deposit evidence {}", evidence_path.display()))?;
    let evidence: VaultBridgeDepositEvidence = serde_json::from_slice(&bytes)
        .with_context(|| format!("decode deposit evidence {}", evidence_path.display()))?;
    evidence.validate().map_err(anyhow::Error::msg)?;
    let derived_deposit_id = vault_bridge_deposit_id(&evidence).map_err(anyhow::Error::msg)?;
    let evidence_root =
        vault_bridge_deposit_evidence_root(&evidence).map_err(anyhow::Error::msg)?;
    let document = serde_json::json!({
        "schema": "postfiat.pfusdc.deposit_evidence_info.v1",
        "evidence": evidence_path,
        "derived_deposit_id": derived_deposit_id,
        "evidence_root": evidence_root,
        "source_domain": evidence.source_domain(),
        "finality_ref": evidence.finality_ref(),
    });
    let encoded = serde_json::to_vec_pretty(&document)?;
    if let Some(path) = output {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &encoded)?;
    }
    println!("{}", String::from_utf8(encoded)?);
    Ok(())
}

fn route_profile_info(profile_path: PathBuf, output: Option<PathBuf>) -> Result<()> {
    let bytes = fs::read(&profile_path)
        .with_context(|| format!("read route profile {}", profile_path.display()))?;
    let profile: VaultBridgeRouteProfileV1 = serde_json::from_slice(&bytes)
        .with_context(|| format!("decode route profile {}", profile_path.display()))?;
    profile.validate().map_err(anyhow::Error::msg)?;
    let profile_hash = profile.profile_hash().map_err(anyhow::Error::msg)?;
    let route_binding = vault_bridge_route_binding(&profile_hash, profile.route_epoch)
        .map_err(anyhow::Error::msg)?;
    let document = serde_json::json!({
        "schema": "postfiat.pfusdc.route_profile_info.v1",
        "profile": profile_path,
        "profile_hash": profile_hash,
        "route_binding": route_binding,
    });
    let encoded = serde_json::to_vec_pretty(&document)?;
    if let Some(path) = output {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &encoded)?;
    }
    println!("{}", String::from_utf8(encoded)?);
    Ok(())
}

async fn program_info(output: Option<PathBuf>) -> Result<()> {
    let client = ProverClient::from_env().await;
    let egress = client.setup(EGRESS_ELF).await?;
    let document = serde_json::json!({
        "schema": "postfiat.pfusdc.tier4_program_info.v1",
        "sp1_sdk_version": "6.3.1",
        "egress": {
            "elf_sha256": hex::encode(Sha256::digest(&*EGRESS_ELF)),
            "program_vkey": egress.verifying_key().bytes32(),
        },
    });
    let bytes = serde_json::to_vec_pretty(&document)?;
    if let Some(path) = output {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &bytes)?;
    }
    println!("{}", String::from_utf8(bytes)?);
    Ok(())
}

async fn prove_egress(
    elf_path: Option<PathBuf>,
    release: EgressRelease,
    witness_path: PathBuf,
    output_dir: PathBuf,
    prove: bool,
) -> Result<()> {
    #[cfg(debug_assertions)]
    if prove {
        anyhow::bail!("Groth16 proving requires a --release build");
    }
    let elf_bytes = elf_path
        .as_ref()
        .map(|path| fs::read(path).with_context(|| format!("read egress ELF {}", path.display())))
        .transpose()?;
    let elf = elf_bytes
        .map(Elf::from)
        .unwrap_or_else(|| EGRESS_ELF.clone());
    let identity = release.identity()?;
    identity.verify_elf(&elf)?;
    let witness_bytes = fs::read(&witness_path)
        .with_context(|| format!("read egress witness {}", witness_path.display()))?;
    let witness: PfUsdcEgressProofWitnessV1 = serde_json::from_slice(&witness_bytes)
        .with_context(|| format!("decode egress witness {}", witness_path.display()))?;
    let expected = verify_egress_witness_v1(&witness)
        .map_err(|error| anyhow::anyhow!("native egress witness verification failed: {error}"))?;
    let expected_public_values = expected
        .canonical_bytes_without_commitment()
        .map_err(|error| anyhow::anyhow!("encode expected public values: {error}"))?;
    let mut stdin = SP1Stdin::new();
    stdin.write_vec(
        serde_cbor::to_vec(&PfUsdcEgressProgramInputV1::Withdrawal(witness.clone()))
            .context("encode egress witness as CBOR")?,
    );
    let client = ProverClient::from_env().await;
    let started = Instant::now();
    let (executed_public_values, report) = client.execute(elf.clone(), stdin.clone()).await?;
    let cycle_tracker = report
        .cycle_tracker
        .iter()
        .map(|(label, cycles)| (label.clone(), *cycles))
        .collect::<BTreeMap<_, _>>();
    let invocation_tracker = report
        .invocation_tracker
        .iter()
        .map(|(label, invocations)| (label.clone(), *invocations))
        .collect::<BTreeMap<_, _>>();
    let executed = executed_public_values.to_vec();
    if executed != expected_public_values {
        fs::create_dir_all(&output_dir)?;
        fs::write(
            output_dir.join("guest-public-values.mismatch.bin"),
            &executed,
        )?;
        fs::write(
            output_dir.join("native-public-values.mismatch.bin"),
            &expected_public_values,
        )?;
        let first_difference = executed
            .iter()
            .zip(&expected_public_values)
            .position(|(guest, native)| guest != native)
            .unwrap_or(executed.len().min(expected_public_values.len()));
        anyhow::bail!(
            "SP1 egress output differs from native canonical public values at byte {first_difference} (guest {} bytes, native {} bytes, cycles {})",
            executed.len(),
            expected_public_values.len(),
            report.total_instruction_count()
        );
    }
    fs::create_dir_all(&output_dir)?;
    fs::write(output_dir.join("public-values.bin"), &executed)?;
    fs::write(
        output_dir.join("public-values.sha3-384"),
        hex::encode(Sha3_384::digest(&executed)),
    )?;
    fs::write(
        output_dir.join("execute-report.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema": "postfiat.pfusdc.egress_execute_report.v1",
            "witness": witness_path,
            "elapsed_ms": started.elapsed().as_millis(),
            "instruction_count": report.total_instruction_count(),
            "cycle_tracker": cycle_tracker,
            "invocation_tracker": invocation_tracker,
            "public_values_bytes": executed.len(),
        }))?,
    )?;
    println!(
        "egress witness executed: {} cycles in {} ms",
        report.total_instruction_count(),
        started.elapsed().as_millis()
    );
    if prove {
        let setup_started = Instant::now();
        let pk = client.setup(elf).await?;
        identity.verify_key(&pk.verifying_key().bytes32())?;
        let proof = client.prove(&pk, stdin).groth16().await?;
        client.verify(&proof, pk.verifying_key(), None)?;
        anyhow::ensure!(
            proof.public_values.to_vec() == expected_public_values,
            "verified Groth16 proof contains unexpected public values"
        );
        fs::write(output_dir.join("proof.bin"), bincode::serialize(&proof)?)?;
        fs::write(output_dir.join("proof-calldata.bin"), proof.bytes())?;
        fs::write(
            output_dir.join("proof-report.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "schema": "postfiat.pfusdc.egress_proof_report.v1",
                "program_vkey": pk.verifying_key().bytes32(),
                "proof_mode": "groth16",
                "setup_and_prove_ms": setup_started.elapsed().as_millis(),
                "proof_bytes": proof.bytes().len(),
                "public_values_bytes": proof.public_values.to_vec().len(),
            }))?,
        )?;
        println!(
            "verified Groth16 proof; vkey {}",
            pk.verifying_key().bytes32()
        );
    }
    Ok(())
}

async fn prove_checkpoint(
    elf_path: Option<PathBuf>,
    release: EgressRelease,
    witness_path: PathBuf,
    output_dir: PathBuf,
    prove: bool,
) -> Result<()> {
    let elf = match elf_path {
        Some(path) => Elf::from(
            fs::read(&path).with_context(|| format!("read egress ELF {}", path.display()))?,
        ),
        None => EGRESS_ELF.clone(),
    };
    let identity = release.identity()?;
    identity.verify_elf(&elf)?;
    #[cfg(debug_assertions)]
    if prove {
        anyhow::bail!("Groth16 proving requires a --release build");
    }
    let witness_bytes = fs::read(&witness_path)
        .with_context(|| format!("read checkpoint witness {}", witness_path.display()))?;
    let witness: PfUsdcCheckpointProofWitnessV1 = serde_json::from_slice(&witness_bytes)
        .with_context(|| format!("decode checkpoint witness {}", witness_path.display()))?;
    let expected = verify_checkpoint_witness_v1(&witness)
        .map_err(|error| anyhow::anyhow!("native checkpoint verification failed: {error}"))?;
    let expected_public_values = expected
        .canonical_bytes_without_commitment()
        .map_err(|error| anyhow::anyhow!("encode checkpoint public values: {error}"))?;
    let mut stdin = SP1Stdin::new();
    stdin.write_vec(
        serde_cbor::to_vec(&PfUsdcEgressProgramInputV1::Checkpoint(witness))
            .context("encode checkpoint witness as CBOR")?,
    );
    let client = ProverClient::from_env().await;
    let started = Instant::now();
    let (executed_public_values, report) = client.execute(elf.clone(), stdin.clone()).await?;
    let executed = executed_public_values.to_vec();
    anyhow::ensure!(
        executed == expected_public_values,
        "SP1 checkpoint output differs from native canonical public values"
    );
    fs::create_dir_all(&output_dir)?;
    fs::write(output_dir.join("public-values.bin"), &executed)?;
    fs::write(
        output_dir.join("public-values.sha3-384"),
        hex::encode(Sha3_384::digest(&executed)),
    )?;
    fs::write(
        output_dir.join("execute-report.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "schema": "postfiat.pfusdc.checkpoint_execute_report.v1",
            "witness": witness_path,
            "elapsed_ms": started.elapsed().as_millis(),
            "instruction_count": report.total_instruction_count(),
            "public_values_bytes": executed.len(),
        }))?,
    )?;
    if prove {
        let pk = client.setup(elf).await?;
        identity.verify_key(&pk.verifying_key().bytes32())?;
        let proof = client.prove(&pk, stdin).groth16().await?;
        client.verify(&proof, pk.verifying_key(), None)?;
        anyhow::ensure!(
            proof.public_values.to_vec() == expected_public_values,
            "verified checkpoint proof contains unexpected public values"
        );
        fs::write(output_dir.join("proof.bin"), bincode::serialize(&proof)?)?;
        fs::write(output_dir.join("proof-calldata.bin"), proof.bytes())?;
    }
    println!(
        "checkpoint witness executed: {} cycles in {} ms",
        report.total_instruction_count(),
        started.elapsed().as_millis()
    );
    Ok(())
}

#[test]
fn only_egress_prover_commands_remain() {
    use clap::CommandFactory;
    let cli = Args::command();
    for name in [
        "arc-ingress",
        "arc-ingress-audit",
        "arc-refund",
        "arc-header-sync",
        "ingress",
        "ingress-capture",
        "ingress-audit",
        "finality-bootstrap",
        "deployment-manifest",
        "bonded-program-info",
        "bonded-route-info",
        "bonded-ingress",
        "bonded-confirmation",
        "bonded-reversion",
        "bonded-age-release",
    ] {
        assert!(cli.find_subcommand(name).is_none(), "{name}");
        assert!(cli.find_subcommand(format!("{name}-capture")).is_none());
    }
    for name in ["program-info", "egress", "checkpoint"] {
        assert!(cli.find_subcommand(name).is_some(), "{name}");
    }
}
