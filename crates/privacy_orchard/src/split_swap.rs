pub(crate) const SPLIT_ID: &str = "asset_orchard.swap.split.v1";
const SPLIT_DOMAIN: &str = "postfiat.asset_orchard.split.values.v1";

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitInput {
    anchor: AssetOrchardFieldElement,
    nullifier: AssetOrchardFieldElement,
    rk: AssetOrchardPoint,
    value_commitment: AssetOrchardPoint,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitOutput {
    cmx: AssetOrchardFieldElement,
    ciphertext: AssetOrchardBoundedBytes,
}

fn split_error() -> AssetOrchardError {
    AssetOrchardError::new("invalid_split_proof", "invalid split swap contribution")
}

impl AssetOrchardSwapLeg {
    fn local_input(
        &self,
        pool: pallas::Base,
        tree: &[String],
    ) -> Result<(AssetOrchardFieldElement, AssetOrchardSwapNoteWitness), AssetOrchardError> {
        let (anchor, path) =
            asset_orchard_merkle_witness_from_commitments(tree, self.input.cmx(pool)?.as_hex())?;
        Ok((anchor, self.witness(pool, path)?))
    }
    pub fn split_input(
        &self,
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        tree: &[String],
    ) -> Result<SplitInput, AssetOrchardError> {
        let pool = AssetOrchardSwapAction::expected_pool_domain(chain, genesis, version)?;
        let (anchor, w) = self.local_input(pool, tree)?;
        Ok(SplitInput {
            anchor,
            nullifier: AssetOrchardFieldElement::from_field(asset_derive_nullifier(
                pool,
                *w.nk,
                *w.note.rho,
                *w.note.psi,
                w.cmx,
            )?),
            rk: AssetOrchardPoint::from_affine(randomized_verification_key_point(&w)?)?,
            value_commitment: crate::asset_orchard::asset_orchard_accounting_value_commitment(
                w.leg().asset_tag,
                w.leg().value,
                random_pallas_scalar_nonzero(),
            )?,
        })
    }
    pub fn split_output(
        &self,
        chain: &str,
        genesis: [u8; 32],
        version: u32,
        index: usize,
        inputs: &[SplitInput; 2],
    ) -> Result<SplitOutput, AssetOrchardError> {
        if index > 1 || inputs[0].anchor != inputs[1].anchor {
            return Err(split_error());
        }
        let pool = AssetOrchardSwapAction::expected_pool_domain(chain, genesis, version)?;
        let rho = asset_output_rho(
            pool,
            inputs[0].anchor.to_field()?,
            [
                inputs[0].nullifier.to_field()?,
                inputs[1].nullifier.to_field()?,
            ],
            [inputs[0].rk.fields()?, inputs[1].rk.fields()?],
            index as u8,
        )?;
        let receipt = self.output(rho)?;
        Ok(SplitOutput {
            cmx: receipt.note.cmx(pool)?,
            ciphertext: crate::asset_orchard_note_encryption::encrypt_view(
                chain,
                genesis,
                version,
                &receipt,
                &self.transmission,
                &self.ovk,
                &mut OsRng,
            )?,
        })
    }
    /// Agree a fresh private field blinding over an authenticated channel.
    /// It is independent of all note and account keys.
    pub fn prove_leg(
        &self,
        proposal: &AssetOrchardSwapAction,
        index: usize,
        tree: &[String],
        blind: pallas::Base,
    ) -> Result<Vec<u8>, AssetOrchardError> {
        if index > 1 || blind == pallas::Base::ZERO || proposal.circuit_id != SPLIT_ID {
            return Err(split_error());
        }
        let f = proposal.public_fields()?;
        let (anchor, w) = self.local_input(f.pool_domain, tree)?;
        if anchor != proposal.anchor {
            return Err(split_error());
        }
        let rho = asset_output_rho(
            f.pool_domain,
            f.anchor,
            f.nullifiers,
            f.randomized_verification_keys,
            index as u8,
        )?;
        let receipt = self.output(rho)?;
        let out =
            AssetOrchardSwapNoteWitness::from_note(f.pool_domain, receipt.note.to_note_opening()?)?;
        let mut terms = [w.leg(), out.leg()];
        if index == 1 {
            terms.swap(0, 1)
        }
        let outputs = [terms[1], terms[0]];
        let mut values = vec![blind];
        for leg in terms.iter().chain(&outputs) {
            values.extend(leg.fields())
        }
        let binding = crate::asset_orchard::poseidon_hash1(SPLIT_DOMAIN, &values)?;
        let mut local = AssetOrchardSwapConservationCircuit::full_shape();
        local.inputs = terms.map(Some);
        local.outputs = outputs.map(Some);
        local.permutation_swap = Some(true);
        local.input_notes[index] = Some(w);
        local.output_notes[index] = Some(out);
        local.public_instance = Some(f.public_instance()?);
        let leg = SplitCircuit {
            local,
            index,
            blind,
        };
        let params = asset_orchard_k15_params()?;
        let pk = keygen_pk(params, split_vk(index)?.clone(), &leg.without_witnesses())
            .map_err(|_| split_error())?;
        let mut public = f.public_instance()?.to_vec();
        public.push(binding);
        let mut transcript = Blake2bWrite::<_, vesta::Affine, Challenge255<_>>::init(vec![]);
        create_proof(
            params,
            &pk,
            &[leg],
            &[&[&public]],
            &mut OsRng,
            &mut transcript,
        )
        .map_err(|_| split_error())?;
        let mut bytes = binding.to_repr().to_vec();
        bytes.extend(transcript.finalize());
        Ok(bytes)
    }
}

pub fn split_proposal(
    chain: &str,
    genesis: [u8; 32],
    version: u32,
    inputs: [SplitInput; 2],
    outputs: [SplitOutput; 2],
    pricing_claim: crate::AssetOrchardPricingClaim,
) -> Result<AssetOrchardSwapAction, AssetOrchardError> {
    use crate::asset_orchard::AssetOrchardSwapAccountingRecord as Record;
    if inputs[0].anchor != inputs[1].anchor {
        return Err(split_error());
    }
    let mut proposal = AssetOrchardSwapAction {
        version: ASSET_ORCHARD_ACTION_VERSION_V1,
        schema: ASSET_ORCHARD_ACTION_SCHEMA_V1.into(),
        pool_id: ASSET_ORCHARD_POOL_ID_V1.into(),
        proof_system_id: ASSET_ORCHARD_PROOF_SYSTEM_ID_V1.into(),
        circuit_id: SPLIT_ID.into(),
        pool_domain: AssetOrchardFieldElement::from_field(
            AssetOrchardSwapAction::expected_pool_domain(chain, genesis, version)?,
        ),
        anchor: inputs[0].anchor.clone(),
        nullifiers: inputs.iter().map(|i| i.nullifier.clone()).collect(),
        randomized_verification_keys: inputs.iter().map(|i| i.rk.clone()).collect(),
        output_commitments: outputs.iter().map(|o| o.cmx.clone()).collect(),
        encrypted_outputs: outputs.iter().map(|o| o.ciphertext.clone()).collect(),
        accounting_inputs: inputs
            .iter()
            .map(|i| Record {
                output_commitment: String::new(),
                value_commitment: i.value_commitment.clone(),
            })
            .collect(),
        accounting_outputs: outputs
            .iter()
            .zip(inputs.iter().rev())
            .map(|(o, i)| Record {
                output_commitment: o.cmx.as_hex().into(),
                value_commitment: i.value_commitment.clone(),
            })
            .collect(),
        pricing_claim,
        fee: 0,
        swap_binding_hash: AssetOrchardSwapBindingHash::from_bytes(&[0; 64]),
        proof: AssetOrchardProofBytes::from_bytes(&[0])?,
        spend_authorization_signatures: vec![
            AssetOrchardSpendAuthSignature::parse_hex(
                "00".repeat(64)
            )?;
            2
        ],
    };
    proposal.swap_binding_hash = AssetOrchardSwapBindingHash::from_bytes(&swap_binding_hash(
        &proposal.public_fields_without_binding_check()?,
    )?);
    proposal.validate()?;
    Ok(proposal)
}

struct SplitCircuit {
    local: AssetOrchardSwapConservationCircuit,
    index: usize,
    blind: pallas::Base,
}
impl Circuit<pallas::Base> for SplitCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;
    fn without_witnesses(&self) -> Self {
        Self {
            local: AssetOrchardSwapConservationCircuit::full_shape(),
            index: self.index,
            blind: pallas::Base::ZERO,
        }
    }
    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        AssetOrchardSwapConservationCircuit::configure(meta)
    }
    fn synthesize(
        &self,
        config: Self::Config,
        layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        self.local
            .synthesize_swap(config, layouter, Some((self.index, self.blind)))
    }
}

type SplitVk = halo2_proofs::plonk::VerifyingKey<vesta::Affine>;
const SPLIT_ASSEMBLIES: [&[u8]; 2] = [
    include_bytes!("../artifacts/asset_orchard_split_v1_0.bin"),
    include_bytes!("../artifacts/asset_orchard_split_v1_1.bin"),
];

fn split_vk(index: usize) -> Result<&'static SplitVk, AssetOrchardError> {
    static KEYS: [OnceLock<Result<SplitVk, AssetOrchardError>>; 2] =
        [OnceLock::new(), OnceLock::new()];
    const EXPECTED:[&str;2]=["418a93b84a21e43db1b8bc45924889983fc980e496b92e98f7dd1ebf0cbd6101cddfa9d07d77c05d934b2c70422f039d","2518e4bccd90ccc445c11463df98bb891b85d8fcd4d4f77323e080777b2e2bca0885250eab4c3bcf57a46831e0bb4b25"];

    KEYS[index]
        .get_or_init(|| {
            let mut cursor = Cursor::new(SPLIT_ASSEMBLIES[index]);
            let assembly = VerifyingKeyPinnedAssembly::read_with_limits(
                &mut cursor,
                VerifyingKeyPinnedAssemblyLimits {
                    max_fixed_commitments: 8192,
                    max_permutation_commitments: 8192,
                    max_selectors: 8192,
                    max_selector_rows: 1usize << ASSET_ORCHARD_SWAP_V1_K,
                },
            )
            .map_err(|_| split_error())?;
            if cursor.position() != SPLIT_ASSEMBLIES[index].len() as u64 {
                return Err(split_error());
            }
            let vk = keygen_vk_from_pinned_assembly::<vesta::Affine, SplitCircuit>(
                asset_orchard_k15_params()?,
                assembly,
            )
            .map_err(|_| split_error())?;
            if asset_orchard_swap_runtime_pinned_vk_fingerprint(&vk) != EXPECTED[index] {
                return Err(split_error());
            }
            Ok(vk)
        })
        .as_ref()
        .map_err(Clone::clone)
}

pub fn attach_split_proofs(
    proposal: &mut AssetOrchardSwapAction,
    proofs: [Vec<u8>; 2],
) -> Result<(), AssetOrchardError> {
    if proposal.circuit_id != SPLIT_ID || proofs[0].len() != proofs[1].len() {
        return Err(split_error());
    }
    let proof = AssetOrchardProofBytes::from_bytes(&proofs.concat())?;
    verify_split_proof(&proof.to_bytes()?, &proposal.public_instance()?)?;
    proposal.proof = proof;
    Ok(())
}
pub(crate) fn verify_split_proof(
    proof: &[u8],
    fields: &[pallas::Base; ASSET_ORCHARD_PUBLIC_INSTANCE_LEN],
) -> Result<(), AssetOrchardError> {
    if proof.len() <= 64 || proof.len() % 2 != 0 {
        return Err(split_error());
    }
    let (left, right) = proof.split_at(proof.len() / 2);
    if left[..32] != right[..32] {
        return Err(split_error());
    }
    let mut public = fields.to_vec();
    public.push(
        Option::<pallas::Base>::from(pallas::Base::from_repr(left[..32].try_into().unwrap()))
            .ok_or_else(split_error)?,
    );
    let params = asset_orchard_k15_params()?;
    for (i, p) in [left, right].iter().enumerate() {
        let mut reader = &p[32..];
        let mut transcript = Blake2bRead::<_, vesta::Affine, Challenge255<_>>::init(&mut reader);
        verify_proof(
            params,
            split_vk(i)?,
            SingleVerifier::new(params),
            &[&[&public]],
            &mut transcript,
        )
        .map_err(|_| split_error())?;
        if !reader.is_empty() {
            return Err(split_error());
        }
    }
    Ok(())
}
