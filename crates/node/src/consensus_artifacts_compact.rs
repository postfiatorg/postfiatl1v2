use super::*;
use postfiat_types::{
    compact_vote::{CompactVoteSet, CompactVoteSetKind},
    CertificateVotes,
};
use std::borrow::Cow;

pub(crate) fn block_votes_for_height(
    genesis: &Genesis,
    height: u64,
    root: &str,
    validators: &[String],
    votes: Vec<BlockCertificateVote>,
) -> io::Result<CertificateVotes<BlockCertificateVote>> {
    if genesis.validator_profile.is_some() {
        return Err(invalid_data(
            "profile block certificate requires consensus V2 precommit",
        ));
    }
    if !genesis.compact_votes_at(height) {
        return Ok(votes.into());
    }
    let vote_set = CompactVoteSet::from_signatures(
        CompactVoteSetKind::BlockCertificate,
        root,
        validators,
        votes.iter().map(|v| {
            (
                v.validator.as_str(),
                v.algorithm_id.as_str(),
                v.signature_hex.as_str(),
            )
        }),
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(CertificateVotes::Compact { vote_set })
}

pub(crate) fn precommit_reference(
    commit: &postfiat_types::ConsensusV2Commit,
) -> io::Result<postfiat_types::PrecommitReference> {
    let qc = &commit.precommit_qc;
    let CertificateVotes::Compact { vote_set } = &qc.votes else {
        return Err(invalid_data(
            "profile block requires compact precommit votes",
        ));
    };
    vote_set
        .check_slot(
            CompactVoteSetKind::Precommit,
            &qc.domain.committee_root,
            &qc.validators,
        )
        .map_err(invalid_data)?;
    Ok(postfiat_types::PrecommitReference {
        certificate_id: qc.certificate_id.clone(),
        signer_positions: vote_set.votes.iter().map(|v| v.signer_position).collect(),
    })
}

/// The signed votes occur once, in the commit. The block's attendance index
/// must reproduce their ordered positions and exact certificate ID.
pub(super) fn check_precommit_reference(
    certificate: &BlockCertificate,
    id: &str,
    commit: Option<&postfiat_types::ConsensusV2Commit>,
    registry: &ValidatorRegistry,
    validators: &[String],
) -> io::Result<()> {
    let commit = commit.ok_or_else(|| invalid_data("profile block requires finality commit"))?;
    let expected = precommit_reference(commit)?;
    if !matches!(&certificate.votes, CertificateVotes::Precommit { precommit } if *precommit == expected)
        || expected.certificate_id != id
        || certificate.registry_root != validator_registry_root(registry, validators)?
        || certificate.validators != validators
        || commit.precommit_qc.validators != validators
        || certificate.quorum != block_certificate_quorum(validators)?
        || certificate.quorum != commit.precommit_qc.quorum
    {
        return Err(invalid_data(
            "profile block differs from its signed precommit",
        ));
    }
    Ok(())
}

pub(super) fn resolve_block_votes<'a>(
    genesis: &Genesis,
    evidence: &BlockEvidence<'_>,
    certificate: &'a BlockCertificate,
    registry: &ValidatorRegistry,
    validators: &[String],
) -> io::Result<Cow<'a, [BlockCertificateVote]>> {
    match &certificate.votes {
        CertificateVotes::Legacy { votes } if !genesis.compact_votes_at(evidence.height) => {
            Ok(Cow::Borrowed(votes))
        }
        CertificateVotes::Compact { vote_set } if genesis.compact_votes_at(evidence.height) => {
            let root = certificate_registry_root(
                &certificate.registry_root,
                registry,
                validators,
                "compact block certificate",
            )?;
            vote_set
                .check_slot(CompactVoteSetKind::BlockCertificate, &root, validators)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            let votes = vote_set
                .votes
                .iter()
                .map(|vote| {
                    let name = &validators[usize::from(vote.signer_position)];
                    let record = validator_registry_record(registry, name)?;
                    if genesis.validator_scheme(&record.algorithm_id).is_err()
                        || vote.scheme.algorithm_id() != record.algorithm_id
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "compact block vote scheme differs from registry",
                        ));
                    }
                    let message =
                        block_certificate_vote_message(genesis, evidence, name, true, &root)?;
                    Ok(BlockCertificateVote {
                        vote_id: block_certificate_vote_id(&message),
                        validator: name.clone(),
                        accept: true,
                        algorithm_id: record.algorithm_id.clone(),
                        registry_root: root.clone(),
                        public_key_hex: String::new(),
                        signature_hex: bytes_to_hex(&vote.signature),
                    })
                })
                .collect::<io::Result<Vec<_>>>()?;
            Ok(Cow::Owned(votes))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "block certificate format differs from activation height",
        )),
    }
}

pub(super) fn compact_block_certificate_id(
    chain_id: &str,
    genesis_hash: &str,
    protocol_version: u32,
    evidence: &BlockEvidence<'_>,
    certificate: &BlockCertificate,
    vote_set: &CompactVoteSet,
) -> io::Result<String> {
    let mut bytes = serde_json::to_vec(&(
        (
            chain_id,
            genesis_hash,
            protocol_version,
            &certificate.registry_root,
        ),
        (
            evidence.height,
            evidence.view,
            evidence.parent_hash,
            evidence.proposer,
            evidence.batch_kind,
            evidence.batch_id,
            evidence.state_root,
            evidence.receipt_ids,
            evidence.fastpay_pre_state_effects,
        ),
        (&certificate.validators, certificate.quorum),
    ))
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    vote_set
        .append_id_field(&mut bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(hash_hex(
        "postfiat.block_certificate.compact-vote.v1",
        &bytes,
    ))
}

/// Historical artifacts can arrive after the live registry has advanced.
/// Use the same effective-height rule as attendance and replay.
pub(crate) fn committee_for_vote_height(
    store: &NodeStore,
    genesis: &Genesis,
    height: u64,
) -> io::Result<(Vec<String>, ValidatorRegistry)> {
    let (names, registry, _, _) = historical_vote_committee(store, genesis, height)?;
    Ok((names, registry))
}

fn historical_vote_committee(
    store: &NodeStore,
    genesis: &Genesis,
    height: u64,
) -> io::Result<(Vec<String>, ValidatorRegistry, u64, GovernanceState)> {
    let governance = store.read_governance()?;
    crate::solana_exit_governance::verify_checker_activation(
        genesis,
        &governance,
        || store.read_ledger(),
        height,
    )?;
    let registry = read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))?;
    let epoch = 1 + governance
        .validator_registry_updates
        .iter()
        .filter(|update| update.activation_height < height)
        .count() as u64;
    let (names, registry) = vote_registry_at(genesis, &governance, &registry, height)?;
    Ok((names, registry, epoch, governance))
}

pub(crate) fn vote_registry_at(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    height: u64,
) -> io::Result<(Vec<String>, ValidatorRegistry)> {
    if let Some(profile) = &genesis.validator_profile {
        let epoch = profile
            .epoch_at(&governance.validator_changes, height)
            .map_err(invalid_data)?;
        let validators = epoch
            .members
            .iter()
            .map(|member| ValidatorRegistryRecord {
                node_id: member.validator_id.clone(),
                algorithm_id: epoch.scheme.algorithm_id().into(),
                public_key_hex: member.key(epoch.scheme).clone(),
            })
            .collect::<Vec<_>>();
        let names = validators.iter().map(|v| v.node_id.clone()).collect();
        return Ok((names, ValidatorRegistry { validators }));
    }
    let committee = crate::block_clock::committee_at(governance, registry, height)?;
    let records = committee
        .validators
        .iter()
        .map(|name| {
            let (algorithm_id, public_key_hex) = committee.key(name).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "missing historical validator record",
                )
            })?;
            Ok(ValidatorRegistryRecord {
                node_id: name.clone(),
                algorithm_id: algorithm_id.clone(),
                public_key_hex: public_key_hex.clone(),
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let registry = ValidatorRegistry {
        validators: records,
    };
    validate_validator_registry_for_validators(&registry, &committee.validators)?;
    Ok((committee.validators, registry))
}

pub(crate) fn vote_context_at(
    data_dir: &Path,
    genesis: &Genesis,
    height: u64,
) -> io::Result<(
    postfiat_types::ConsensusV2Domain,
    postfiat_ordering_fast::ConsensusV2ValidatorSet,
)> {
    if genesis.compact_vote_activation_height.is_none() {
        return live_consensus_v2_context(data_dir);
    }
    let store = NodeStore::new(data_dir);
    let (_, registry, epoch, governance) = historical_vote_committee(&store, genesis, height)?;
    consensus_context(genesis, &registry, epoch, &governance, height)
}

fn consensus_context(
    genesis: &Genesis,
    registry: &ValidatorRegistry,
    legacy_epoch: u64,
    governance: &GovernanceState,
    height: u64,
) -> io::Result<(
    postfiat_types::ConsensusV2Domain,
    postfiat_ordering_fast::ConsensusV2ValidatorSet,
)> {
    let names = registry
        .validators
        .iter()
        .map(|r| r.node_id.clone())
        .collect::<Vec<_>>();
    let (set, epoch) =
        validator_set_for_height(genesis, governance, registry, &names, height, legacy_epoch)?;
    let domain = postfiat_ordering_fast::consensus_v2_domain(
        genesis.chain_id.clone(),
        genesis_hash(genesis),
        genesis.protocol_version,
        epoch,
        &set,
    );
    Ok((domain, set))
}

pub(crate) fn validator_set_for_height(
    genesis: &Genesis,
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    names: &[String],
    height: u64,
    legacy_epoch: u64,
) -> io::Result<(postfiat_ordering_fast::ConsensusV2ValidatorSet, u64)> {
    let records = names
        .iter()
        .map(|name| {
            let r = validator_registry_record(registry, name)?;
            Ok(postfiat_ordering_fast::ConsensusV2Validator {
                validator_id: name.clone(),
                public_key_hex: r.public_key_hex.clone(),
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    #[cfg(feature = "new-devnet-accounts")]
    if let Some(hash) = genesis.root_account_hash {
        let profile = genesis
            .validator_profile
            .as_ref()
            .ok_or_else(|| invalid_data("missing validator registrations"))?;
        let epoch = profile
            .epoch_at(&governance.validator_changes, height)
            .map_err(invalid_data)?;
        if records.len() != epoch.members.len() {
            return Err(invalid_data("profile validator count mismatch"));
        }
        for m in &epoch.members {
            let r = validator_registry_record(registry, &m.validator_id)?;
            if r.algorithm_id != epoch.scheme.algorithm_id()
                || r.public_key_hex != *m.key(epoch.scheme)
            {
                return Err(invalid_data(
                    "validator registry differs from effective suite or key",
                ));
            }
        }
        return Ok((
            postfiat_ordering_fast::ConsensusV2ValidatorSet::for_profile(
                records,
                epoch.scheme,
                epoch.digest(hash).map_err(invalid_data)?,
            )
            .map_err(invalid_data)?,
            epoch.number,
        ));
    }
    let _ = (governance, height);
    let mut set =
        postfiat_ordering_fast::ConsensusV2ValidatorSet::try_new(records).map_err(invalid_data)?;
    set.compact_vote_activation_height = genesis.compact_vote_activation_height;
    Ok((set, legacy_epoch))
}

/// Validate the certificate slots before relaying a peer-supplied file or staging
/// it in the transport inbox. Block vote signatures also bind the batch's
/// execution results, which the apply path verifies after local execution.
pub fn check_transport_certificate(data_dir: &Path, json: &str) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let file: BlockCertificateFile = serde_json::from_str(json).map_err(invalid_data)?;
    check_transport_certificate_file(data_dir, &genesis, &file)
}

pub(crate) fn check_transport_certificate_file(
    data_dir: &Path,
    genesis: &Genesis,
    file: &BlockCertificateFile,
) -> io::Result<()> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    let store = NodeStore::new(data_dir);
    if !genesis.compact_votes_at(file.block_height) {
        if file.certificate.votes.legacy().is_none() {
            return Err(invalid(
                "unexpected compact block certificate before activation",
            ));
        }
        if let Some(commit) = file.consensus_v2_commit.as_ref() {
            if !matches!(
                commit.proposal.signature,
                postfiat_types::ProposalSignature::Legacy { .. }
            ) || commit.prepare_qc.votes.legacy().is_none()
                || commit.precommit_qc.votes.legacy().is_none()
                || commit.prior_qcs.iter().any(|q| q.votes.legacy().is_none())
                || commit.timeout_certificate.as_ref().is_some_and(|tc| {
                    !matches!(tc.votes, postfiat_types::TimeoutVotes::Legacy { .. })
                })
            {
                return Err(invalid(
                    "unexpected compact consensus evidence before activation",
                ));
            }
        }
        return Ok(());
    }
    let (names, registry, epoch, governance) =
        historical_vote_committee(&store, genesis, file.block_height)?;
    let root = validator_registry_root(&registry, &names)?;
    if genesis.validator_profile.is_some() {
        check_precommit_reference(
            &file.certificate,
            &file.certificate_id,
            file.consensus_v2_commit.as_ref(),
            &registry,
            &names,
        )?;
    } else {
        let CertificateVotes::Compact { vote_set } = &file.certificate.votes else {
            return Err(invalid("missing compact block certificate"));
        };
        if file.certificate.validators != names
            || file.certificate.registry_root != root
            || file.certificate.quorum != names.len() * 2 / 3 + 1
            || vote_set.votes.iter().any(|v| {
                names
                    .get(usize::from(v.signer_position))
                    .and_then(|id| registry.validators.iter().find(|r| &r.node_id == id))
                    .is_none_or(|r| {
                        genesis.validator_scheme(&r.algorithm_id).ok() != Some(v.scheme)
                    })
            })
        {
            return Err(invalid("compact block certificate committee mismatch"));
        }
        vote_set
            .check_slot(CompactVoteSetKind::BlockCertificate, &root, &names)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    }
    let commit = file
        .consensus_v2_commit
        .as_ref()
        .ok_or_else(|| invalid("missing compact consensus commit"))?;
    let (domain, set) =
        consensus_context(genesis, &registry, epoch, &governance, file.block_height)?;
    if commit.proposal.round.height != file.block_height
        || commit.proposal.round.view != file.view
        || commit.proposal.proposer != file.proposer
        || domain.chain_id != file.chain_id
        || domain.genesis_hash != file.genesis_hash
        || domain.protocol_version != file.protocol_version
    {
        return Err(invalid("compact commit does not match envelope"));
    }
    postfiat_ordering_fast::verify_consensus_v2_commit(
        &domain,
        &set,
        commit,
        &Default::default(),
        live_consensus_v2_timeout_qc_merge_activation_height(data_dir)?,
    )
    .map_err(invalid_data)?;
    Ok(())
}

/// The committee used by a trusted node when serving a committed block.
pub fn compact_vote_registry_at(data_dir: &Path, height: u64) -> io::Result<serde_json::Value> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    if !genesis.compact_votes_at(height) || height > store.read_chain_tip()?.height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a committed compact-vote height",
        ));
    }
    compact_registry_response(&store, &genesis, height)
}

pub fn next_profile_vote_registry(data_dir: &Path) -> io::Result<Option<serde_json::Value>> {
    let store = NodeStore::try_new_read_only(data_dir)?;
    let genesis = store.read_genesis()?;
    if genesis.validator_profile.is_none() {
        return Ok(None);
    }
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
    let height = tip
        .height
        .checked_add(1)
        .ok_or_else(|| invalid_data("block height overflow"))?;
    compact_registry_response(&store, &genesis, height).map(Some)
}

fn compact_registry_response(
    store: &NodeStore,
    genesis: &Genesis,
    height: u64,
) -> io::Result<serde_json::Value> {
    let (names, registry, epoch, governance) = historical_vote_committee(store, genesis, height)?;
    let root = validator_registry_root(&registry, &names)?;
    let (domain, _) = consensus_context(genesis, &registry, epoch, &governance, height)?;
    let mut response = serde_json::json!({"schema":"postfiat-validators-v1","height":height,"chain_id":domain.chain_id,
        "genesis_hash":domain.genesis_hash,"protocol_version":domain.protocol_version,
        "validator_count":names.len(),"registry_root":root,"committee_root":domain.committee_root,
        "source_file":VALIDATOR_REGISTRY_FILE,"validators":registry.validators});
    if let Some(profile) = &genesis.validator_profile {
        let epoch = profile
            .epoch_at(&governance.validator_changes, height)
            .map_err(invalid_data)?;
        response["schema"] = "postfiat-validators-v2".into();
        response["bindings"] = serde_json::to_value(epoch.members).map_err(invalid_data)?;
        response["epoch"] = epoch.number.into();
        response["vote_scheme"] = epoch.scheme.algorithm_id().into();
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::signature::SignatureScheme;
    use postfiat_types::compact_vote::CompactVote;

    #[test]
    fn block_id_vector_including_a_fastpay_effect() {
        let root = std::array::from_fn(|i| i as u8);
        let set = CompactVoteSet {
            kind: CompactVoteSetKind::BlockCertificate,
            committee_root: root,
            committee_size: 4,
            votes: [0u16, 1, 3]
                .into_iter()
                .map(|p| CompactVote {
                    signer_position: p,
                    scheme: SignatureScheme::MlDsa65,
                    signature: (0..3309).map(|i| (i + p) as u8).collect(),
                })
                .collect(),
        };
        let certificate = BlockCertificate {
            validators: (0..4).map(|i| format!("validator-{i}")).collect(),
            quorum: 3,
            registry_root: bytes_to_hex(&root),
            votes: CertificateVotes::Compact {
                vote_set: set.clone(),
            },
        };
        let effect = serde_json::from_value(serde_json::json!({
            "schema":"postfiat-fastpay-version-fence-v1","operation":"transfer","origin":"ordered_recovery","committee_epoch":1,"registry_root":"2".repeat(96),
            "lock_id":"3".repeat(96),"inputs":[{"id":"owned","version":0}],"decision":"cancelled","decided_at_height":3,"next_versions":[{"id":"owned","version":1}]
        })).unwrap();
        let effects = [effect];
        for (fences, expected) in [(&[][..],"7bea885d5cd99fc171c204663e317d10f7d3fa2a36be4cf087a2f9d32f26ca9720b7b4b5c61ece7908c70ce7999678fa"),(&effects[..],"491cf1e23ff65805abe5bb8d0731060425efb184f729fd5ff99a6eec4116f1399b92714142eb14e1df35f2b7db314081")] {
            let evidence=BlockEvidence{height:3,view:0,parent_hash:&"d".repeat(96),proposer:"validator-3",batch_kind:"transparent",batch_id:&"4".repeat(96),
            state_root:&"f".repeat(96),bridge_exit_root:None,pftl_uniswap_receipt_root:None,external_lane_export_root:None,time_and_late_votes_root:None,
            receipt_ids:&["6".repeat(96)],fastpay_pre_state_effects:fences};
            assert_eq!(compact_block_certificate_id("postfiat-compact-vote-vector",&"a".repeat(96),1,&evidence,&certificate,&set).unwrap(),expected);
        }
    }
}
