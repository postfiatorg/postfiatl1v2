// Pre-cutover (`v4` swap, `v2` private egress / private primary) witness synthesis.
//
// Provenance: verbatim witness synthesis from `public/main` (`6f5d014b3`) paired with
// `configure_legacy_asset_orchard_v4_circuit` (the exact `public/main` constraint system)
// and the pinned `pow5_v4.bin` / `pow5_v2.bin` verifying keys.
//
// Used exclusively by upgraded builders while `asset_orchard_sound_circuits_v1_activation_height`
// is unset or strictly in the future (`next_height < H`), so users and tooling keep working
// seamlessly across a rolling binary upgrade before the activation height. Once the next block
// reaches `H`, builders switch to the sound `v5`/`v3` circuits.

#[derive(Clone, Debug)]
pub(super) struct PreCutoverAssetOrchardPrivateEgressV2Circuit(
    pub(super) AssetOrchardPrivateEgressCircuit,
);

impl PreCutoverAssetOrchardPrivateEgressV2Circuit {
    pub(super) fn full_shape() -> Self {
        Self(AssetOrchardPrivateEgressCircuit::full_shape())
    }
}

impl Circuit<pallas::Base> for PreCutoverAssetOrchardPrivateEgressV2Circuit {
    type Config = LegacyAssetOrchardV4CircuitConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self(self.0.without_witnesses())
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        configure_legacy_asset_orchard_v4_circuit(meta)
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        AssetOrchardSinsemillaChip::load(config.sinsemilla.clone(), &mut layouter)?;
        let public_values = self
            .0
            .public_instance
            .unwrap_or([pallas::Base::ZERO; ASSET_ORCHARD_PRIVATE_EGRESS_PUBLIC_INSTANCE_LEN]);
        let public_cells = layouter.assign_region(
            || "asset-orchard private egress public instance shape",
            |mut region| {
                let mut cells = Vec::with_capacity(public_values.len());
                for (row, value) in public_values.iter().copied().enumerate() {
                    cells.push(region.assign_advice(
                        || "private egress public instance",
                        config.advice[0],
                        row,
                        || Value::known(value),
                    )?);
                }
                Ok(cells)
            },
        )?;
        for (row, cell) in public_cells.iter().enumerate() {
            layouter.constrain_instance(cell.cell(), config.instance, row)?;
        }
        for row in [5usize, 6usize] {
            v4_synthesize_range_check(
                &mut layouter,
                &config,
                public_cells[row].clone(),
                Value::known(public_values[row]),
                ASSET_ORCHARD_ASSET_TAG_BITS,
            )?;
        }
        for row in [7usize, 8usize] {
            v4_synthesize_range_check(
                &mut layouter,
                &config,
                public_cells[row].clone(),
                Value::known(public_values[row]),
                ASSET_ORCHARD_VALUE_BITS,
            )?;
        }
        let h_action_cells =
            v4_synthesize_private_egress_h_action_binding(&mut layouter, &config, public_values)?;
        for (cell, instance_row) in h_action_cells.public_inputs {
            layouter.constrain_instance(cell.cell(), config.instance, instance_row)?;
        }
        layouter.constrain_instance(
            h_action_cells.action_context[0].cell(),
            config.instance,
            11,
        )?;
        layouter.constrain_instance(
            h_action_cells.action_context[1].cell(),
            config.instance,
            12,
        )?;

        if let Some(note) = &self.0.note {
            let ecc_chip =
                AssetOrchardEccChip::construct(config.ecc.clone(), CircuitVersion::AnchoredBase);
            let sinsemilla_chip = AssetOrchardSinsemillaChip::construct(config.sinsemilla.clone());
            let empty_swap_public_instance =
                [pallas::Base::ZERO; ASSET_ORCHARD_PUBLIC_INSTANCE_LEN];
            let leg_cells = vec![
                public_cells[5].clone(),
                public_cells[6].clone(),
                public_cells[7].clone(),
            ];
            v4_synthesize_note_commitment(
                &mut layouter,
                &config,
                sinsemilla_chip,
                ecc_chip,
                "private egress input note".to_string(),
                note,
                public_cells[0].clone(),
                public_values[0],
                public_cells[1].clone(),
                &[],
                empty_swap_public_instance,
                &leg_cells,
                Some(2),
                None,
                Some((3, 4)),
            )?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(super) struct PreCutoverAssetOrchardSwapV4Circuit(
    pub(super) AssetOrchardSwapConservationCircuit,
);

impl PreCutoverAssetOrchardSwapV4Circuit {
    pub(super) fn full_shape() -> Self {
        Self(AssetOrchardSwapConservationCircuit::full_shape())
    }
}

impl Circuit<pallas::Base> for PreCutoverAssetOrchardSwapV4Circuit {
    type Config = LegacyAssetOrchardV4CircuitConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self(self.0.without_witnesses())
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        configure_legacy_asset_orchard_v4_circuit(meta)
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        AssetOrchardSinsemillaChip::load(config.sinsemilla.clone(), &mut layouter)?;
        let input0 = AssetOrchardSwapConservationCircuit::leg_values(self.0.inputs[0]);
        let input1 = AssetOrchardSwapConservationCircuit::leg_values(self.0.inputs[1]);
        let output0 = AssetOrchardSwapConservationCircuit::leg_values(self.0.outputs[0]);
        let output1 = AssetOrchardSwapConservationCircuit::leg_values(self.0.outputs[1]);

        let private_cells = layouter.assign_region(
            || "asset-orchard private conservation",
            |mut region| {
                let mut range_cells = Vec::new();
                let mut input_cells = [Vec::new(), Vec::new()];
                let mut output_cells = [Vec::new(), Vec::new()];
                let mut selector_cells = Vec::with_capacity(3);
                for row in 0..3 {
                    config.q_conservation.enable(&mut region, row)?;
                    let selector_cell = region.assign_advice(
                        || "swap selector",
                        config.advice[0],
                        row,
                        || self.0.permutation_selector_for_row(row),
                    )?;
                    selector_cells.push(selector_cell);
                    let bit_len = if row == 2 {
                        ASSET_ORCHARD_VALUE_BITS
                    } else {
                        ASSET_ORCHARD_ASSET_TAG_BITS
                    };
                    let input0_cell = region.assign_advice(
                        || "input 0",
                        config.advice[1],
                        row,
                        || input0[row],
                    )?;
                    let input1_cell = region.assign_advice(
                        || "input 1",
                        config.advice[2],
                        row,
                        || input1[row],
                    )?;
                    let output0_cell = region.assign_advice(
                        || "output 0",
                        config.advice[3],
                        row,
                        || output0[row],
                    )?;
                    let output1_cell = region.assign_advice(
                        || "output 1",
                        config.advice[4],
                        row,
                        || output1[row],
                    )?;
                    input_cells[0].push(input0_cell.clone());
                    input_cells[1].push(input1_cell.clone());
                    output_cells[0].push(output0_cell.clone());
                    output_cells[1].push(output1_cell.clone());
                    range_cells.push((input0_cell, input0[row], bit_len));
                    range_cells.push((input1_cell, input1[row], bit_len));
                    range_cells.push((output0_cell, output0[row], bit_len));
                    range_cells.push((output1_cell, output1[row], bit_len));
                }
                let first_selector_cell = selector_cells[0].cell();
                for selector_cell in selector_cells.iter().skip(1) {
                    region.constrain_equal(first_selector_cell, selector_cell.cell())?;
                }

                config.q_asset_tag_nonzero.enable(&mut region, 0)?;
                region.assign_advice(
                    || "input 0 asset tag lo inverse",
                    config.advice[5],
                    0,
                    || input0[0].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "input 0 asset tag hi inverse",
                    config.advice[5],
                    1,
                    || input0[1].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "input 1 asset tag lo inverse",
                    config.advice[6],
                    0,
                    || input1[0].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "input 1 asset tag hi inverse",
                    config.advice[6],
                    1,
                    || input1[1].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "output 0 asset tag lo inverse",
                    config.advice[7],
                    0,
                    || output0[0].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "output 0 asset tag hi inverse",
                    config.advice[7],
                    1,
                    || output0[1].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "output 1 asset tag lo inverse",
                    config.advice[8],
                    0,
                    || output1[0].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "output 1 asset tag hi inverse",
                    config.advice[8],
                    1,
                    || output1[1].map(invert_or_zero),
                )?;

                let value_row = 2;
                config.q_value_nonzero.enable(&mut region, value_row)?;
                region.assign_advice(
                    || "input 0 value inverse",
                    config.advice[5],
                    value_row,
                    || input0[value_row].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "input 1 value inverse",
                    config.advice[6],
                    value_row,
                    || input1[value_row].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "output 0 value inverse",
                    config.advice[7],
                    value_row,
                    || output0[value_row].map(invert_or_zero),
                )?;
                region.assign_advice(
                    || "output 1 value inverse",
                    config.advice[8],
                    value_row,
                    || output1[value_row].map(invert_or_zero),
                )?;
                Ok(V4PrivateConservationCells {
                    range_cells,
                    input_cells,
                    output_cells,
                })
            },
        )?;
        for (cell, value, bit_len) in private_cells.range_cells.iter() {
            v4_synthesize_range_check(&mut layouter, &config, cell.clone(), *value, *bit_len)?;
        }

        let public_values = self
            .0
            .public_instance
            .unwrap_or([pallas::Base::ZERO; ASSET_ORCHARD_PUBLIC_INSTANCE_LEN]);
        let public_cells = layouter.assign_region(
            || "asset-orchard public instance shape",
            |mut region| {
                let mut cells = Vec::with_capacity(public_values.len());
                for (row, value) in public_values.iter().copied().enumerate() {
                    let assigned_value = if row == 16 { pallas::Base::ZERO } else { value };
                    cells.push(region.assign_advice(
                        || "public instance",
                        config.advice[0],
                        row,
                        || Value::known(assigned_value),
                    )?);
                }
                for row in [2usize, 8usize] {
                    config.q_public_distinct.enable(&mut region, row)?;
                    let left = public_values[row];
                    let right = public_values[row + 1];
                    region.assign_advice(
                        || "public distinct inverse",
                        config.advice[1],
                        row,
                        || Value::known(invert_or_zero(left - right)),
                    )?;
                }
                Ok(cells)
            },
        )?;
        for (row, cell) in public_cells.iter().enumerate() {
            layouter.constrain_instance(cell.cell(), config.instance, row)?;
        }
        for row in 10..=15 {
            v4_synthesize_range_check(
                &mut layouter,
                &config,
                public_cells[row].clone(),
                Value::known(public_values[row]),
                ASSET_ORCHARD_ASSET_TAG_BITS,
            )?;
        }
        let (rounding_remainder_cell, rounding_slack_cell, rounding_remainder, rounding_slack) =
            layouter.assign_region(
                || "asset-orchard pricing claim binding",
                |mut region| {
                    config.q_pricing_binding.enable(&mut region, 0)?;
                    for (column, public_row) in [
                        (0usize, 17usize),
                        (1, 18),
                        (2, 19),
                        (3, 20),
                        (6, 21),
                        (7, 22),
                    ] {
                        let copied = region.assign_advice(
                            || "pricing public value",
                            config.advice[column],
                            0,
                            || Value::known(public_values[public_row]),
                        )?;
                        region.constrain_equal(copied.cell(), public_cells[public_row].cell())?;
                    }
                    for (column, private_cell) in [
                        (4usize, &private_cells.input_cells[0][2]),
                        (5usize, &private_cells.input_cells[1][2]),
                    ] {
                        let copied = region.assign_advice(
                            || "pricing private value",
                            config.advice[column],
                            0,
                            || private_cell.value().copied(),
                        )?;
                        region.constrain_equal(copied.cell(), private_cell.cell())?;
                    }
                    for (column, private_cell) in [
                        (0usize, &private_cells.input_cells[0][0]),
                        (1usize, &private_cells.input_cells[0][1]),
                        (2usize, &private_cells.input_cells[1][0]),
                        (3usize, &private_cells.input_cells[1][1]),
                    ] {
                        let copied = region.assign_advice(
                            || "pricing private asset tag",
                            config.advice[column],
                            1,
                            || private_cell.value().copied(),
                        )?;
                        region.constrain_equal(copied.cell(), private_cell.cell())?;
                    }
                    let (remainder, slack) = pricing_rounding_witness(
                        self.0.inputs[0],
                        self.0.inputs[1],
                        self.0.public_instance,
                    );
                    let remainder_cell = region.assign_advice(
                        || "pricing rounding remainder",
                        config.advice[4],
                        1,
                        || remainder,
                    )?;
                    let slack_cell = region.assign_advice(
                        || "pricing rounding slack",
                        config.advice[5],
                        1,
                        || slack,
                    )?;
                    Ok((remainder_cell, slack_cell, remainder, slack))
                },
            )?;
        v4_synthesize_range_check(
            &mut layouter,
            &config,
            rounding_remainder_cell,
            rounding_remainder,
            ASSET_ORCHARD_PRICING_ROUNDING_BITS,
        )?;
        v4_synthesize_range_check(
            &mut layouter,
            &config,
            rounding_slack_cell,
            rounding_slack,
            ASSET_ORCHARD_PRICING_ROUNDING_BITS,
        )?;
        let h_action_cells = v4_synthesize_h_action_binding(&mut layouter, &config, public_values)?;
        for (cell, instance_row) in h_action_cells.public_inputs {
            layouter.constrain_instance(cell.cell(), config.instance, instance_row)?;
        }
        layouter.constrain_instance(
            h_action_cells.action_context[0].cell(),
            config.instance,
            26,
        )?;
        layouter.constrain_instance(
            h_action_cells.action_context[1].cell(),
            config.instance,
            27,
        )?;
        let ecc_chip =
            AssetOrchardEccChip::construct(config.ecc.clone(), CircuitVersion::AnchoredBase);
        let sinsemilla_chip = AssetOrchardSinsemillaChip::construct(config.sinsemilla.clone());
        let note_witness_count = self.0.note_witness_count();
        if note_witness_count != 0 && note_witness_count != ASSET_ORCHARD_LEG_COUNT * 2 {
            return Err(Error::Synthesis);
        }
        if note_witness_count == ASSET_ORCHARD_LEG_COUNT * 2 {
            for (index, note) in self.0.input_notes.iter().enumerate() {
                let note = note.as_ref().ok_or(Error::Synthesis)?;
                v4_synthesize_note_commitment(
                    &mut layouter,
                    &config,
                    sinsemilla_chip.clone(),
                    ecc_chip.clone(),
                    format!("input note {index}"),
                    note,
                    public_cells[0].clone(),
                    public_values[0],
                    public_cells[1].clone(),
                    &public_cells,
                    public_values,
                    &private_cells.input_cells[index],
                    Some(2 + index),
                    None,
                    None,
                )?;
            }
            for (index, note) in self.0.output_notes.iter().enumerate() {
                let note = note.as_ref().ok_or(Error::Synthesis)?;
                v4_synthesize_note_commitment(
                    &mut layouter,
                    &config,
                    sinsemilla_chip.clone(),
                    ecc_chip.clone(),
                    format!("output note {index}"),
                    note,
                    public_cells[0].clone(),
                    public_values[0],
                    public_cells[1].clone(),
                    &public_cells,
                    public_values,
                    &private_cells.output_cells[index],
                    None,
                    Some(8 + index),
                    None,
                )?;
            }
        }
        Ok(())
    }
}

struct V4PrivateConservationCells {
    range_cells: Vec<(
        AssignedCell<pallas::Base, pallas::Base>,
        Value<pallas::Base>,
        usize,
    )>,
    input_cells: [Vec<AssignedCell<pallas::Base, pallas::Base>>; ASSET_ORCHARD_LEG_COUNT],
    output_cells: [Vec<AssignedCell<pallas::Base, pallas::Base>>; ASSET_ORCHARD_LEG_COUNT],
}

#[derive(Clone)]
enum V4PoseidonAssignedSource {
    Constant(pallas::Base),
    Cell {
        value: pallas::Base,
        cell: AssignedCell<pallas::Base, pallas::Base>,
    },
}

struct V4NoteSourceBitCells {
    pool_domain: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    asset_tag_lo: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    asset_tag_hi: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    gd_x: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    gd_y_sign: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    pkd_x: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    pkd_y_sign: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    value: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    rho: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    psi: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    padding: Vec<AssignedCell<pallas::Base, pallas::Base>>,
    gd_x_cell: AssignedCell<pallas::Base, pallas::Base>,
    gd_y_sign_cell: AssignedCell<pallas::Base, pallas::Base>,
    pkd_x_cell: AssignedCell<pallas::Base, pallas::Base>,
    pkd_y_sign_cell: AssignedCell<pallas::Base, pallas::Base>,
    nk_cell: AssignedCell<pallas::Base, pallas::Base>,
    rho_cell: AssignedCell<pallas::Base, pallas::Base>,
    psi_cell: AssignedCell<pallas::Base, pallas::Base>,
}

impl V4NoteSourceBitCells {
    fn source(
        &self,
        source: AssetNoteMessageSource,
    ) -> &[AssignedCell<pallas::Base, pallas::Base>] {
        match source {
            AssetNoteMessageSource::PoolDomain => &self.pool_domain,
            AssetNoteMessageSource::AssetTagLo => &self.asset_tag_lo,
            AssetNoteMessageSource::AssetTagHi => &self.asset_tag_hi,
            AssetNoteMessageSource::GdX => &self.gd_x,
            AssetNoteMessageSource::GdYSign => &self.gd_y_sign,
            AssetNoteMessageSource::PkdX => &self.pkd_x,
            AssetNoteMessageSource::PkdYSign => &self.pkd_y_sign,
            AssetNoteMessageSource::Value => &self.value,
            AssetNoteMessageSource::Rho => &self.rho,
            AssetNoteMessageSource::Psi => &self.psi,
            AssetNoteMessageSource::Padding => &self.padding,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn v4_synthesize_note_commitment(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    sinsemilla_chip: AssetOrchardSinsemillaChip,
    ecc_chip: AssetOrchardEccChip,
    label: String,
    note: &AssetOrchardSwapNoteWitness,
    pool_domain_cell: AssignedCell<pallas::Base, pallas::Base>,
    pool_domain: pallas::Base,
    anchor_cell: AssignedCell<pallas::Base, pallas::Base>,
    public_cells: &[AssignedCell<pallas::Base, pallas::Base>],
    public_values: [pallas::Base; ASSET_ORCHARD_PUBLIC_INSTANCE_LEN],
    leg_cells: &[AssignedCell<pallas::Base, pallas::Base>],
    public_nullifier_row: Option<usize>,
    public_output_row: Option<usize>,
    public_rk_rows: Option<(usize, usize)>,
) -> Result<(), Error> {
    if leg_cells.len() != 3 {
        return Err(Error::Synthesis);
    }
    let source_bits = v4_synthesize_note_source_bits(
        layouter,
        config,
        &label,
        note,
        pool_domain_cell.clone(),
        pool_domain,
        leg_cells,
    )?;
    let mut piece_bits = vec![
        Vec::<AssignedCell<pallas::Base, pallas::Base>>::new();
        ASSET_ORCHARD_NOTE_MESSAGE_PIECE_COUNT
    ];
    for segment in asset_note_message_segments() {
        let source = source_bits.source(segment.source);
        piece_bits[segment.piece_index].extend_from_slice(
            &source[segment.source_bit_offset..segment.source_bit_offset + segment.bit_len],
        );
    }
    let mut piece_subpieces = Vec::with_capacity(piece_bits.len());
    for (piece_index, bits) in piece_bits.iter().enumerate() {
        let piece = v4_synthesize_packed_bit_subpiece(
            layouter,
            config,
            &format!("{label} message piece {piece_index}"),
            bits,
        )?;
        piece_subpieces.push(vec![piece]);
    }
    let cmx = v4_synthesize_sinsemilla_commitment_from_assigned_subpieces(
        layouter,
        &config.message_piece,
        sinsemilla_chip.clone(),
        ecc_chip.clone(),
        AssetOrchardCommitDomain::NoteCommit,
        "asset note commitment",
        "asset note assigned message piece",
        &piece_subpieces,
        Value::known(*note.note.rcm),
    )?;
    if let Some(row) = public_output_row {
        layouter.constrain_instance(cmx.inner().cell(), config.instance, row)?;
        let output_index = row.checked_sub(8).ok_or(Error::Synthesis)?;
        if output_index >= ASSET_ORCHARD_LEG_COUNT {
            return Err(Error::Synthesis);
        }
        v4_synthesize_asset_output_rho(
            layouter,
            config,
            &format!("{label} output rho"),
            public_cells,
            public_values,
            output_index,
            source_bits.rho_cell.clone(),
        )?;
    } else {
        let cmx_cell = cmx.inner().cell();
        layouter.assign_region(
            || format!("{label} private input cmx"),
            |mut region| {
                let expected_cmx = region.assign_advice(
                    || "private input cmx",
                    config.advice[0],
                    0,
                    || Value::known(note.cmx),
                )?;
                region.constrain_equal(cmx_cell, expected_cmx.cell())?;
                Ok(())
            },
        )?;
    }
    if let Some(row) = public_nullifier_row {
        let input_index = row.checked_sub(2).ok_or(Error::Synthesis)?;
        let nullifier = v4_synthesize_asset_nullifier(
            layouter,
            config,
            &format!("{label} nullifier"),
            pool_domain,
            note,
            pool_domain_cell,
            source_bits.nk_cell.clone(),
            source_bits.rho_cell.clone(),
            source_bits.psi_cell.clone(),
            cmx.inner().clone(),
        )?;
        layouter.constrain_instance(nullifier.cell(), config.instance, row)?;
        let (public_rk_x_row, public_rk_y_row) =
            public_rk_rows.unwrap_or((4 + input_index * 2, 5 + input_index * 2));
        v4_synthesize_input_spend_authority(
            layouter,
            config,
            ecc_chip,
            sinsemilla_chip,
            &format!("{label} spend authority"),
            note,
            &source_bits,
            public_rk_x_row,
            public_rk_y_row,
        )?;
        v4_synthesize_input_merkle_anchor(
            layouter,
            config,
            &format!("{label} merkle anchor"),
            note,
            cmx.inner().clone(),
            anchor_cell,
        )?;
    }
    Ok(())
}

fn v4_synthesize_asset_output_rho(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    public_cells: &[AssignedCell<pallas::Base, pallas::Base>],
    public_values: [pallas::Base; ASSET_ORCHARD_PUBLIC_INSTANCE_LEN],
    output_index: usize,
    rho_cell: AssignedCell<pallas::Base, pallas::Base>,
) -> Result<(), Error> {
    if public_cells.len() != ASSET_ORCHARD_PUBLIC_INSTANCE_LEN {
        return Err(Error::Synthesis);
    }
    let output_index_u8 = u8::try_from(output_index).map_err(|_| Error::Synthesis)?;
    let inputs = asset_output_rho_poseidon_inputs(
        public_values[0],
        public_values[1],
        [public_values[2], public_values[3]],
        [
            crate::asset_orchard::RandomizedVerificationKeyFields {
                x: public_values[4],
                y: public_values[5],
            },
            crate::asset_orchard::RandomizedVerificationKeyFields {
                x: public_values[6],
                y: public_values[7],
            },
        ],
        output_index_u8,
    )
    .map_err(|_| Error::Synthesis)?;
    let sources = [
        V4PoseidonAssignedSource::Constant(inputs[0]),
        V4PoseidonAssignedSource::Constant(inputs[1]),
        V4PoseidonAssignedSource::Cell {
            value: inputs[2],
            cell: public_cells[0].clone(),
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[3],
            cell: public_cells[1].clone(),
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[4],
            cell: public_cells[2].clone(),
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[5],
            cell: public_cells[3].clone(),
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[6],
            cell: public_cells[4].clone(),
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[7],
            cell: public_cells[5].clone(),
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[8],
            cell: public_cells[6].clone(),
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[9],
            cell: public_cells[7].clone(),
        },
        V4PoseidonAssignedSource::Constant(inputs[10]),
    ];
    let computed = v4_synthesize_poseidon_hash1_from_sources(layouter, config, label, &sources)?;
    layouter.assign_region(
        || format!("{label} binding"),
        |mut region| {
            let computed =
                computed.copy_advice(|| "computed output rho", &mut region, config.advice[0], 0)?;
            let rho =
                rho_cell.copy_advice(|| "note output rho", &mut region, config.advice[1], 0)?;
            region.constrain_equal(computed.cell(), rho.cell())?;
            Ok(())
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn v4_synthesize_input_spend_authority(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    ecc_chip: AssetOrchardEccChip,
    sinsemilla_chip: AssetOrchardSinsemillaChip,
    label: &str,
    note: &AssetOrchardSwapNoteWitness,
    source_bits: &V4NoteSourceBitCells,
    public_rk_x_row: usize,
    public_rk_y_row: usize,
) -> Result<(), Error> {
    let authority = note.spend_authority.as_ref().ok_or(Error::Synthesis)?;
    let ak = NonIdentityPoint::new(
        ecc_chip.clone(),
        layouter.namespace(|| format!("{label} ak")),
        Value::known(*authority.ak),
    )?;
    let alpha = ScalarFixed::new(
        ecc_chip.clone(),
        layouter.namespace(|| format!("{label} alpha")),
        Value::known(*authority.alpha),
    )?;
    let spend_auth_g =
        FixedPoint::from_inner(ecc_chip.clone(), AssetOrchardFullScalarBase::SpendAuthG);
    let (alpha_commitment, _) =
        spend_auth_g.mul(layouter.namespace(|| format!("{label} [alpha]G")), alpha)?;
    let rk = alpha_commitment.add(layouter.namespace(|| format!("{label} rk")), &ak)?;
    layouter.constrain_instance(rk.inner().x().cell(), config.instance, public_rk_x_row)?;
    layouter.constrain_instance(rk.inner().y().cell(), config.instance, public_rk_y_row)?;

    let g_d = v4_synthesize_encoded_note_point(
        layouter,
        config,
        ecc_chip.clone(),
        &format!("{label} g_d"),
        *note.note.g_d,
        source_bits.gd_x_cell.clone(),
        source_bits.gd_y_sign_cell.clone(),
    )?;
    let ivk_ecc_chip = ecc_chip.clone();
    let pk_d = v4_synthesize_encoded_note_point(
        layouter,
        config,
        ecc_chip,
        &format!("{label} pk_d"),
        *note.note.pk_d,
        source_bits.pkd_x_cell.clone(),
        source_bits.pkd_y_sign_cell.clone(),
    )?;
    let ivk = v4_synthesize_orchard_commit_ivk(
        layouter,
        config,
        sinsemilla_chip,
        ak.inner().x().clone(),
        source_bits.nk_cell.clone(),
        Value::known(*authority.rivk),
        &format!("{label} commit ivk"),
    )?;
    let ivk = ScalarVar::from_base(
        ivk_ecc_chip,
        layouter.namespace(|| format!("{label} ivk scalar")),
        ivk.inner(),
    )?;
    let (derived_pk_d, _) = g_d.mul(layouter.namespace(|| format!("{label} [ivk]g_d")), ivk)?;
    derived_pk_d.constrain_equal(
        layouter.namespace(|| format!("{label} pk_d equality")),
        &pk_d,
    )?;
    Ok(())
}

fn v4_synthesize_encoded_note_point(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    ecc_chip: AssetOrchardEccChip,
    label: &str,
    point: pallas::Affine,
    x_cell: AssignedCell<pallas::Base, pallas::Base>,
    y_sign_cell: AssignedCell<pallas::Base, pallas::Base>,
) -> Result<NonIdentityPoint<pallas::Affine, AssetOrchardEccChip>, Error> {
    let point = NonIdentityPoint::new(
        ecc_chip,
        layouter.namespace(|| format!("{label} point")),
        Value::known(point),
    )?;
    layouter.assign_region(
        || format!("{label} x binding"),
        |mut region| {
            let point_x =
                point
                    .inner()
                    .x()
                    .copy_advice(|| "point x", &mut region, config.advice[0], 0)?;
            let encoded_x = x_cell.copy_advice(|| "encoded x", &mut region, config.advice[1], 0)?;
            region.constrain_equal(point_x.cell(), encoded_x.cell())?;
            Ok(())
        },
    )?;
    let y_bits = v4_synthesize_range_decomposition(
        layouter,
        config,
        format!("{label} y parity bits"),
        point.inner().y().clone(),
        point.inner().y().value().copied(),
        255,
    )?;
    layouter.assign_region(
        || format!("{label} y sign binding"),
        |mut region| {
            let y_lsb = y_bits[0].copy_advice(|| "y lsb", &mut region, config.advice[0], 0)?;
            let encoded_sign =
                y_sign_cell.copy_advice(|| "encoded y sign", &mut region, config.advice[1], 0)?;
            region.constrain_equal(y_lsb.cell(), encoded_sign.cell())?;
            Ok(())
        },
    )?;
    Ok(point)
}

fn v4_synthesize_orchard_commit_ivk(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    sinsemilla_chip: AssetOrchardSinsemillaChip,
    ak_x_cell: AssignedCell<pallas::Base, pallas::Base>,
    nk_cell: AssignedCell<pallas::Base, pallas::Base>,
    rivk: Value<pallas::Scalar>,
    label: &str,
) -> Result<halo2_gadgets::ecc::X<pallas::Affine, AssetOrchardEccChip>, Error> {
    let mut bits = v4_synthesize_range_decomposition(
        layouter,
        config,
        format!("{label} ak bits"),
        ak_x_cell.clone(),
        ak_x_cell.value().copied(),
        255,
    )?;
    bits.extend(v4_synthesize_range_decomposition(
        layouter,
        config,
        format!("{label} nk bits"),
        nk_cell.clone(),
        nk_cell.value().copied(),
        255,
    )?);
    let mut piece_subpieces = Vec::with_capacity(3);
    for (piece_index, chunk) in bits
        .chunks(ASSET_ORCHARD_NOTE_MESSAGE_PIECE_BITS)
        .enumerate()
    {
        let piece = v4_synthesize_packed_bit_subpiece(
            layouter,
            config,
            &format!("{label} message piece {piece_index}"),
            chunk,
        )?;
        piece_subpieces.push(vec![piece]);
    }
    let ecc_chip = AssetOrchardEccChip::construct(config.ecc.clone(), CircuitVersion::AnchoredBase);
    let piece_prefix = format!("{label} assigned message piece");
    v4_synthesize_sinsemilla_commitment_from_assigned_subpieces(
        layouter,
        &config.message_piece,
        sinsemilla_chip,
        ecc_chip,
        AssetOrchardCommitDomain::CommitIvk,
        label,
        &piece_prefix,
        &piece_subpieces,
        rivk,
    )
}

fn v4_synthesize_input_merkle_anchor(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    note: &AssetOrchardSwapNoteWitness,
    cmx_cell: AssignedCell<pallas::Base, pallas::Base>,
    anchor_cell: AssignedCell<pallas::Base, pallas::Base>,
) -> Result<(), Error> {
    let witness = note.merkle_witness.as_ref().ok_or(Error::Synthesis)?;
    let merkle_chip_1 = AssetOrchardMerkleChip::construct(config.merkle_1.clone());
    let merkle_chip_2 = AssetOrchardMerkleChip::construct(config.merkle_2.clone());
    let path = AssetOrchardMerklePath::construct(
        [merkle_chip_1, merkle_chip_2],
        AssetOrchardMerkleHashDomain,
        Value::known(witness.position),
        Value::known(witness.auth_path),
    );
    let root = path.calculate_root(layouter.namespace(|| label.to_string()), cmx_cell)?;
    layouter.assign_region(
        || format!("{label} public anchor binding"),
        |mut region| {
            let root =
                root.copy_advice(|| "computed merkle root", &mut region, config.advice[0], 0)?;
            let anchor =
                anchor_cell.copy_advice(|| "public anchor", &mut region, config.advice[1], 0)?;
            region.constrain_equal(root.cell(), anchor.cell())?;
            Ok(())
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn v4_synthesize_note_source_bits(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    note: &AssetOrchardSwapNoteWitness,
    pool_domain_cell: AssignedCell<pallas::Base, pallas::Base>,
    pool_domain: pallas::Base,
    leg_cells: &[AssignedCell<pallas::Base, pallas::Base>],
) -> Result<V4NoteSourceBitCells, Error> {
    let (gd_x, gd_y_sign) = point_encoding_fields(*note.note.g_d)?;
    let (pkd_x, pkd_y_sign) = point_encoding_fields(*note.note.pk_d)?;
    let extra = layouter.assign_region(
        || format!("{label} note private fields"),
        |mut region| {
            let gd_x_cell =
                region.assign_advice(|| "g_d x", config.advice[0], 0, || Value::known(gd_x))?;
            let gd_y_sign_cell = region.assign_advice(
                || "g_d y sign",
                config.advice[1],
                0,
                || Value::known(gd_y_sign),
            )?;
            let pkd_x_cell =
                region.assign_advice(|| "pk_d x", config.advice[2], 0, || Value::known(pkd_x))?;
            let pkd_y_sign_cell = region.assign_advice(
                || "pk_d y sign",
                config.advice[3],
                0,
                || Value::known(pkd_y_sign),
            )?;
            let rho_cell = region.assign_advice(
                || "rho",
                config.advice[4],
                0,
                || Value::known(*note.note.rho),
            )?;
            let psi_cell = region.assign_advice(
                || "psi",
                config.advice[5],
                0,
                || Value::known(*note.note.psi),
            )?;
            let nk_cell =
                region.assign_advice(|| "nk", config.advice[7], 0, || Value::known(*note.nk))?;
            let padding_cell = region.assign_advice(
                || "zero padding",
                config.advice[6],
                0,
                || Value::known(pallas::Base::ZERO),
            )?;
            Ok((
                gd_x_cell,
                gd_y_sign_cell,
                pkd_x_cell,
                pkd_y_sign_cell,
                rho_cell,
                psi_cell,
                nk_cell,
                padding_cell,
            ))
        },
    )?;

    Ok(V4NoteSourceBitCells {
        pool_domain: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} pool_domain bits"),
            pool_domain_cell,
            Value::known(pool_domain),
            255,
        )?,
        asset_tag_lo: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} asset_tag_lo bits"),
            leg_cells[0].clone(),
            Value::known(pallas::Base::from_u128(note.note.asset_tag.lo)),
            ASSET_ORCHARD_ASSET_TAG_BITS,
        )?,
        asset_tag_hi: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} asset_tag_hi bits"),
            leg_cells[1].clone(),
            Value::known(pallas::Base::from_u128(note.note.asset_tag.hi)),
            ASSET_ORCHARD_ASSET_TAG_BITS,
        )?,
        gd_x: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} g_d x bits"),
            extra.0.clone(),
            Value::known(gd_x),
            255,
        )?,
        gd_y_sign: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} g_d y sign bits"),
            extra.1.clone(),
            Value::known(gd_y_sign),
            1,
        )?,
        pkd_x: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} pk_d x bits"),
            extra.2.clone(),
            Value::known(pkd_x),
            255,
        )?,
        pkd_y_sign: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} pk_d y sign bits"),
            extra.3.clone(),
            Value::known(pkd_y_sign),
            1,
        )?,
        value: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} value bits"),
            leg_cells[2].clone(),
            Value::known(pallas::Base::from(note.note.value)),
            ASSET_ORCHARD_VALUE_BITS,
        )?,
        rho: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} rho bits"),
            extra.4.clone(),
            Value::known(*note.note.rho),
            255,
        )?,
        psi: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} psi bits"),
            extra.5.clone(),
            Value::known(*note.note.psi),
            255,
        )?,
        padding: v4_synthesize_range_decomposition(
            layouter,
            config,
            format!("{label} padding bits"),
            extra.7,
            Value::known(pallas::Base::ZERO),
            3,
        )?,
        gd_x_cell: extra.0,
        gd_y_sign_cell: extra.1,
        pkd_x_cell: extra.2,
        pkd_y_sign_cell: extra.3,
        nk_cell: extra.6,
        rho_cell: extra.4,
        psi_cell: extra.5,
    })
}

fn v4_synthesize_h_action_binding(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    public_values: [pallas::Base; ASSET_ORCHARD_PUBLIC_INSTANCE_LEN],
) -> Result<HActionBindingCells, Error> {
    let inputs = h_action_poseidon_inputs_from_public_instance(&public_values)
        .map_err(|_| Error::Synthesis)?;
    let sources = h_action_input_sources(inputs);
    v4_synthesize_poseidon_sponge(
        layouter,
        config,
        "asset-orchard h_action poseidon binding",
        &sources,
    )
}

fn v4_synthesize_private_egress_h_action_binding(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    public_values: [pallas::Base; ASSET_ORCHARD_PRIVATE_EGRESS_PUBLIC_INSTANCE_LEN],
) -> Result<HActionBindingCells, Error> {
    let inputs = private_egress_h_action_poseidon_inputs_from_public_instance(&public_values)
        .map_err(|_| Error::Synthesis)?;
    let sources = private_egress_h_action_input_sources(inputs);
    v4_synthesize_poseidon_sponge(
        layouter,
        config,
        "asset-orchard private egress h_action poseidon binding",
        &sources,
    )
}

#[allow(clippy::too_many_arguments)]
fn v4_synthesize_asset_nullifier(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    pool_domain: pallas::Base,
    note: &AssetOrchardSwapNoteWitness,
    pool_domain_cell: AssignedCell<pallas::Base, pallas::Base>,
    nk_cell: AssignedCell<pallas::Base, pallas::Base>,
    rho_cell: AssignedCell<pallas::Base, pallas::Base>,
    psi_cell: AssignedCell<pallas::Base, pallas::Base>,
    cmx_cell: AssignedCell<pallas::Base, pallas::Base>,
) -> Result<AssignedCell<pallas::Base, pallas::Base>, Error> {
    let inputs = asset_derive_nullifier_poseidon_inputs(
        pool_domain,
        *note.nk,
        *note.note.rho,
        *note.note.psi,
        note.cmx,
    )
    .map_err(|_| Error::Synthesis)?;
    let sources = [
        V4PoseidonAssignedSource::Constant(inputs[0]),
        V4PoseidonAssignedSource::Constant(inputs[1]),
        V4PoseidonAssignedSource::Constant(inputs[2]),
        V4PoseidonAssignedSource::Cell {
            value: inputs[3],
            cell: pool_domain_cell,
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[4],
            cell: nk_cell,
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[5],
            cell: rho_cell,
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[6],
            cell: psi_cell,
        },
        V4PoseidonAssignedSource::Cell {
            value: inputs[7],
            cell: cmx_cell,
        },
    ];
    v4_synthesize_poseidon_hash1_from_sources(layouter, config, label, &sources)
}

fn v4_synthesize_poseidon_hash1_from_sources(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    sources: &[V4PoseidonAssignedSource],
) -> Result<AssignedCell<pallas::Base, pallas::Base>, Error> {
    let assigned = v4_assign_poseidon_sources(layouter, config, label, sources)?;
    Ok(v4_pow5_sponge_outputs(layouter, config, label, assigned)?[0].clone())
}

fn v4_assign_poseidon_sources(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    sources: &[V4PoseidonAssignedSource],
) -> Result<Vec<AssignedCell<pallas::Base, pallas::Base>>, Error> {
    layouter.assign_region(
        || format!("{label} inputs"),
        |mut region| {
            sources
                .iter()
                .enumerate()
                .map(|(row, source)| match source {
                    V4PoseidonAssignedSource::Constant(value) => region
                        .assign_advice_from_constant(
                            || "poseidon constant input",
                            config.advice[0],
                            row,
                            *value,
                        ),
                    V4PoseidonAssignedSource::Cell { value, cell } => {
                        let assigned = region.assign_advice(
                            || "poseidon constrained input",
                            config.advice[0],
                            row,
                            || Value::known(*value),
                        )?;
                        region.constrain_equal(assigned.cell(), cell.cell())?;
                        Ok(assigned)
                    }
                })
                .collect()
        },
    )
}

fn v4_pow5_sponge_outputs(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    inputs: Vec<AssignedCell<pallas::Base, pallas::Base>>,
) -> Result<[AssignedCell<pallas::Base, pallas::Base>; 2], Error> {
    if inputs.is_empty() {
        return Err(Error::Synthesis);
    }
    let chip = Pow5Chip::construct(config.poseidon.clone());
    let mut sponge = Sponge::<
        pallas::Base,
        Pow5Chip<pallas::Base, ASSET_ORCHARD_POSEIDON_WIDTH, ASSET_ORCHARD_POSEIDON_RATE>,
        P128Pow5T3,
        Absorbing<PaddedWord<pallas::Base>, ASSET_ORCHARD_POSEIDON_RATE>,
        AssetOrchardZeroCapacityDomain,
        ASSET_ORCHARD_POSEIDON_WIDTH,
        ASSET_ORCHARD_POSEIDON_RATE,
    >::new(chip, layouter.namespace(|| format!("{label} initialize")))?;
    let odd = inputs.len() % ASSET_ORCHARD_POSEIDON_RATE != 0;
    for (index, input) in inputs.into_iter().enumerate() {
        sponge.absorb(
            layouter.namespace(|| format!("{label} absorb {index}")),
            PaddedWord::Message(input),
        )?;
    }
    if odd {
        sponge.absorb(
            layouter.namespace(|| format!("{label} zero padding")),
            PaddedWord::Padding(pallas::Base::ZERO),
        )?;
    }
    let mut squeezing =
        sponge.finish_absorbing(layouter.namespace(|| format!("{label} finish")))?;
    let output0 = squeezing.squeeze(layouter.namespace(|| format!("{label} output 0")))?;
    let output1 = squeezing.squeeze(layouter.namespace(|| format!("{label} output 1")))?;
    Ok([output0, output1])
}

fn v4_synthesize_poseidon_sponge(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    inputs: &[HActionInputSource],
) -> Result<HActionBindingCells, Error> {
    let (assigned, public_inputs) = layouter.assign_region(
        || format!("{label} inputs"),
        |mut region| {
            let mut assigned = Vec::with_capacity(inputs.len());
            let mut public_inputs = Vec::new();
            for (row, source) in inputs.iter().copied().enumerate() {
                let cell = match source {
                    HActionInputSource::Constant(value) => region.assign_advice_from_constant(
                        || "h_action constant input",
                        config.advice[0],
                        row,
                        value,
                    )?,
                    HActionInputSource::Public {
                        value,
                        row: instance_row,
                    } => {
                        let cell = region.assign_advice(
                            || "h_action public input",
                            config.advice[0],
                            row,
                            || Value::known(value),
                        )?;
                        public_inputs.push((cell.clone(), instance_row));
                        cell
                    }
                };
                assigned.push(cell);
            }
            Ok((assigned, public_inputs))
        },
    )?;
    let final_cells = v4_pow5_sponge_outputs(layouter, config, label, assigned)?;
    Ok(HActionBindingCells {
        action_context: [final_cells[0].clone(), final_cells[1].clone()],
        public_inputs,
    })
}

fn v4_synthesize_range_check(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    target_cell: AssignedCell<pallas::Base, pallas::Base>,
    target_value: Value<pallas::Base>,
    bit_len: usize,
) -> Result<(), Error> {
    layouter.assign_region(
        || "asset-orchard range check",
        |mut region| {
            let mut acc_value = Value::known(pallas::Base::ZERO);
            let mut final_acc = None;
            for bit_index in 0..bit_len {
                config.q_range.enable(&mut region, bit_index)?;
                let bit_value = bit_from_field_value(target_value, bit_index);
                let weight = two_pow(bit_index);
                let next_acc_value = acc_value
                    .zip(bit_value)
                    .map(|(acc, bit)| acc + bit * weight);
                region.assign_fixed(
                    || "range weight",
                    config.fixed[0],
                    bit_index,
                    || Value::known(weight),
                )?;
                region.assign_advice(|| "range bit", config.advice[0], bit_index, || bit_value)?;
                region.assign_advice(
                    || "range accumulator",
                    config.advice[1],
                    bit_index,
                    || acc_value,
                )?;
                let next_cell = region.assign_advice(
                    || "range next accumulator",
                    config.advice[2],
                    bit_index,
                    || next_acc_value,
                )?;
                acc_value = next_acc_value;
                final_acc = Some(next_cell);
            }
            let final_acc = final_acc.ok_or(Error::Synthesis)?;
            let target_copy = target_cell.copy_advice(
                || "range target copy",
                &mut region,
                config.advice[3],
                bit_len,
            )?;
            region.constrain_equal(final_acc.cell(), target_copy.cell())?;
            Ok(())
        },
    )
}

fn v4_synthesize_range_decomposition(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: String,
    target_cell: AssignedCell<pallas::Base, pallas::Base>,
    target_value: Value<pallas::Base>,
    bit_len: usize,
) -> Result<Vec<AssignedCell<pallas::Base, pallas::Base>>, Error> {
    layouter.assign_region(
        || label.clone(),
        |mut region| {
            let mut acc_value = Value::known(pallas::Base::ZERO);
            let mut final_acc = None;
            let mut bits = Vec::with_capacity(bit_len);
            for bit_index in 0..bit_len {
                config.q_range.enable(&mut region, bit_index)?;
                let bit_value = bit_from_field_value(target_value, bit_index);
                let weight = two_pow(bit_index);
                let next_acc_value = acc_value
                    .zip(bit_value)
                    .map(|(acc, bit)| acc + bit * weight);
                region.assign_fixed(
                    || "range weight",
                    config.fixed[0],
                    bit_index,
                    || Value::known(weight),
                )?;
                let bit_cell = region.assign_advice(
                    || "range bit",
                    config.advice[0],
                    bit_index,
                    || bit_value,
                )?;
                bits.push(bit_cell);
                region.assign_advice(
                    || "range accumulator",
                    config.advice[1],
                    bit_index,
                    || acc_value,
                )?;
                let next_cell = region.assign_advice(
                    || "range next accumulator",
                    config.advice[2],
                    bit_index,
                    || next_acc_value,
                )?;
                acc_value = next_acc_value;
                final_acc = Some(next_cell);
            }
            let final_acc = final_acc.ok_or(Error::Synthesis)?;
            let target_copy = target_cell.copy_advice(
                || "range target copy",
                &mut region,
                config.advice[3],
                bit_len,
            )?;
            region.constrain_equal(final_acc.cell(), target_copy.cell())?;
            Ok(bits)
        },
    )
}

fn v4_synthesize_packed_bit_subpiece(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &LegacyAssetOrchardV4CircuitConfig,
    label: &str,
    bits: &[AssignedCell<pallas::Base, pallas::Base>],
) -> Result<AssetOrchardAssignedSubpiece, Error> {
    if bits.is_empty() {
        return Err(Error::Synthesis);
    }
    layouter.assign_region(
        || format!("{label} packed bit subpiece"),
        |mut region| {
            let mut acc_value = Value::known(pallas::Base::ZERO);
            let mut final_acc = None;
            for (bit_index, bit) in bits.iter().enumerate() {
                config.q_range.enable(&mut region, bit_index)?;
                let weight = two_pow(bit_index);
                let bit_cell =
                    bit.copy_advice(|| "subpiece bit", &mut region, config.advice[0], bit_index)?;
                let next_acc_value = acc_value
                    .zip(bit_cell.value().copied())
                    .map(|(acc, bit)| acc + bit * weight);
                region.assign_fixed(
                    || "subpiece bit weight",
                    config.fixed[0],
                    bit_index,
                    || Value::known(weight),
                )?;
                region.assign_advice(
                    || "subpiece accumulator",
                    config.advice[1],
                    bit_index,
                    || acc_value,
                )?;
                let next_cell = region.assign_advice(
                    || "subpiece next accumulator",
                    config.advice[2],
                    bit_index,
                    || next_acc_value,
                )?;
                acc_value = next_acc_value;
                final_acc = Some(next_cell);
            }
            let final_acc = final_acc.ok_or(Error::Synthesis)?;
            let packed = region.assign_advice(
                || "packed subpiece",
                config.advice[3],
                bits.len(),
                || acc_value,
            )?;
            region.constrain_equal(final_acc.cell(), packed.cell())?;
            Ok(AssetOrchardAssignedSubpiece::unsound_unchecked(
                packed,
                bits.len(),
            ))
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn v4_synthesize_sinsemilla_commitment_from_assigned_subpieces(
    layouter: &mut impl Layouter<pallas::Base>,
    message_piece_config: &LegacyMessagePieceConstraintConfig,
    sinsemilla_chip: AssetOrchardSinsemillaChip,
    ecc_chip: AssetOrchardEccChip,
    domain: AssetOrchardCommitDomain,
    commit_label: &str,
    piece_prefix: &str,
    piece_subpieces: &[Vec<AssetOrchardAssignedSubpiece>],
    rcm: Value<pallas::Scalar>,
) -> Result<halo2_gadgets::ecc::X<pallas::Affine, AssetOrchardEccChip>, Error> {
    let mut message_pieces = Vec::with_capacity(piece_subpieces.len());
    for (index, subpieces) in piece_subpieces.iter().enumerate() {
        let label = format!("{piece_prefix} {index}");
        let mut total_bits = 0usize;
        let subpiece_values = subpieces
            .iter()
            .map(|subpiece| {
                if total_bits >= 64 {
                    return Err(Error::Synthesis);
                }
                total_bits += subpiece.num_bits();
                Ok(subpiece.value())
            })
            .collect::<Result<Vec<_>, Error>>()?;
        if total_bits == 0
            || total_bits % crate::asset_orchard_sinsemilla::ASSET_ORCHARD_SINSEMILLA_K != 0
        {
            return Err(Error::Synthesis);
        }
        let piece = halo2_gadgets::sinsemilla::MessagePiece::from_subpieces(
            sinsemilla_chip.clone(),
            layouter.namespace(|| format!("{label} value")),
            subpiece_values,
        )?;
        let piece_cell = piece.inner().cell_value();
        layouter.assign_region(
            || format!("{label} assigned subpiece binding"),
            |mut region| {
                let mut bit_offset = 0usize;
                let mut accumulator_value = Value::known(pallas::Base::ZERO);
                let mut final_accumulator = None;
                for (row, subpiece) in subpieces.iter().enumerate() {
                    message_piece_config.q_accumulate.enable(&mut region, row)?;
                    let weight = two_pow(bit_offset);
                    let subpiece_cell = subpiece.inner().copy_advice(
                        || "message subpiece",
                        &mut region,
                        message_piece_config.subpiece,
                        row,
                    )?;
                    let next_accumulator_value = accumulator_value
                        .zip(subpiece_cell.value().copied())
                        .map(|(accumulator, subpiece)| accumulator + subpiece * weight);
                    region.assign_fixed(
                        || "message subpiece weight",
                        message_piece_config.weight,
                        row,
                        || Value::known(weight),
                    )?;
                    region.assign_advice(
                        || "message piece accumulator",
                        message_piece_config.accumulator,
                        row,
                        || accumulator_value,
                    )?;
                    let next_accumulator = region.assign_advice(
                        || "message piece next accumulator",
                        message_piece_config.next_accumulator,
                        row,
                        || next_accumulator_value,
                    )?;
                    bit_offset += subpiece.num_bits();
                    accumulator_value = next_accumulator_value;
                    final_accumulator = Some(next_accumulator);
                }
                let final_accumulator = final_accumulator.ok_or(Error::Synthesis)?;
                let piece_cell = piece_cell.copy_advice(
                    || "message piece",
                    &mut region,
                    message_piece_config.piece,
                    subpieces.len(),
                )?;
                region.constrain_equal(final_accumulator.cell(), piece_cell.cell())?;
                Ok(())
            },
        )?;
        message_pieces.push(piece);
    }
    let message =
        halo2_gadgets::sinsemilla::Message::from_pieces(sinsemilla_chip.clone(), message_pieces);
    let domain =
        halo2_gadgets::sinsemilla::CommitDomain::new(sinsemilla_chip, ecc_chip.clone(), &domain);
    let rcm = ScalarFixed::new(ecc_chip, layouter.namespace(|| "asset note rcm"), rcm)?;
    let (cmx, _) = domain.short_commit(
        layouter.namespace(|| commit_label.to_string()),
        message,
        rcm,
    )?;
    Ok(cmx)
}
