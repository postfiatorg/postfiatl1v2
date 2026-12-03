use super::*;
use crate::asset_orchard::ASSET_ORCHARD_NOTE_COMMIT_DOMAIN_V1;
use crate::asset_orchard_sinsemilla::{
    AssetOrchardHashDomain, AssetOrchardMessagePieceConstraintConfig,
};
use halo2_gadgets::sinsemilla::{HashDomain, Message, MessagePiece};
use halo2_proofs::dev::MockProver;

fn assign_forged_range_check_region(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &AssetOrchardSwapConservationConfig,
    label: &str,
    target_cell: AssignedCell<pallas::Base, pallas::Base>,
    target_value: pallas::Base,
    bit_len: usize,
    override_first_bit: Option<pallas::Base>,
) -> Result<Vec<AssignedCell<pallas::Base, pallas::Base>>, Error> {
    assert!(bit_len > 0);
    layouter.assign_region(
        || label.to_string(),
        |mut region| {
            let mut bits = Vec::with_capacity(bit_len);
            let mut final_acc = None;
            for bit_index in 0..bit_len {
                config.q_range.enable(&mut region, bit_index)?;
                let weight = two_pow(bit_index);
                let bit_val = if bit_index == 0 {
                    override_first_bit.unwrap_or(pallas::Base::ZERO)
                } else {
                    pallas::Base::ZERO
                };
                let (acc_val, next_acc_val) = if bit_index + 1 == bit_len {
                    // Choose acc on the final row so next_acc = target_value regardless
                    // of whether target_value fits in bit_len bits or matches `bits`.
                    (target_value - bit_val * weight, target_value)
                } else {
                    (pallas::Base::ZERO, bit_val * weight)
                };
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
                    || Value::known(bit_val),
                )?;
                bits.push(bit_cell);
                region.assign_advice(
                    || "range accumulator",
                    config.advice[1],
                    bit_index,
                    || Value::known(acc_val),
                )?;
                let next_cell = region.assign_advice(
                    || "range next accumulator",
                    config.advice[2],
                    bit_index,
                    || Value::known(next_acc_val),
                )?;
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

fn assign_forged_packed_bit_subpiece_region(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &AssetOrchardSwapConservationConfig,
    label: &str,
    bits: &[AssignedCell<pallas::Base, pallas::Base>],
    forged_packed: pallas::Base,
) -> Result<AssignedCell<pallas::Base, pallas::Base>, Error> {
    assert!(!bits.is_empty());
    layouter.assign_region(
        || label.to_string(),
        |mut region| {
            let mut final_acc = None;
            for (bit_index, bit) in bits.iter().enumerate() {
                config.q_range.enable(&mut region, bit_index)?;
                let weight = two_pow(bit_index);
                let bit_cell =
                    bit.copy_advice(|| "subpiece bit", &mut region, config.advice[0], bit_index)?;
                let (acc_val, next_acc_val) = if bit_index + 1 == bits.len() {
                    let acc = bit_cell
                        .value()
                        .copied()
                        .map(|b| forged_packed - b * weight);
                    (acc, Value::known(forged_packed))
                } else {
                    let next = bit_cell.value().copied().map(|b| b * weight);
                    (Value::known(pallas::Base::ZERO), next)
                };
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
                    || acc_val,
                )?;
                let next_cell = region.assign_advice(
                    || "subpiece next accumulator",
                    config.advice[2],
                    bit_index,
                    || next_acc_val,
                )?;
                final_acc = Some(next_cell);
            }
            let final_acc = final_acc.ok_or(Error::Synthesis)?;
            let packed = region.assign_advice(
                || "packed subpiece",
                config.advice[3],
                bits.len(),
                || Value::known(forged_packed),
            )?;
            region.constrain_equal(final_acc.cell(), packed.cell())?;
            Ok(packed)
        },
    )
}

#[derive(Clone, Debug)]
struct ForgedRangeCheckCircuit {
    target: pallas::Base,
    bit_len: usize,
    override_first_bit: Option<pallas::Base>,
}

impl Circuit<pallas::Base> for ForgedRangeCheckCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            target: pallas::Base::ZERO,
            bit_len: self.bit_len,
            override_first_bit: None,
        }
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        AssetOrchardSwapConservationCircuit::configure(meta)
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        AssetOrchardSinsemillaChip::load(config.sinsemilla.clone(), &mut layouter)?;
        let target_cell = layouter.assign_region(
            || "target witness",
            |mut region| {
                region.assign_advice(
                    || "target",
                    config.advice[0],
                    0,
                    || Value::known(self.target),
                )
            },
        )?;
        layouter.constrain_instance(target_cell.cell(), config.instance, 0)?;
        assign_forged_range_check_region(
            &mut layouter,
            &config,
            "asset-orchard range check (forged accumulator)",
            target_cell,
            self.target,
            self.bit_len,
            self.override_first_bit,
        )?;
        Ok(())
    }
}

#[test]
fn claim_a_range_check_accepts_out_of_range_targets_under_production_cs() {
    let cases = [
        ("64-bit target = 2^64", 64usize, pallas::Base::from_u128(1u128 << 64)),
        ("64-bit target = p - 1 (-1)", 64, -pallas::Base::ONE),
        (
            "128-bit target = 2^128",
            128,
            two_pow(128),
        ),
        (
            "32-bit target = 2^32",
            32,
            pallas::Base::from(1u64 << 32),
        ),
        ("32-bit target = p - 1 (-1)", 32, -pallas::Base::ONE),
        ("1-bit target = 42", 1, pallas::Base::from(42)),
    ];
    for (name, bit_len, target) in cases {
        let circuit = ForgedRangeCheckCircuit {
            target,
            bit_len,
            override_first_bit: None,
        };
        let prover = MockProver::run(11, &circuit, vec![vec![target]]).expect("mock prover");
        let verify_result = prover.verify();
        println!(
            "CLAIM A range_check [{name}]: bit_len={bit_len} target={target:?} verify={verify_result:?}"
        );
        assert!(
            verify_result.is_ok(),
            "expected under-constrained q_range to accept {name}, got {verify_result:?}"
        );
    }

    // Sanity check: q_range IS enabled and still enforces bit * (bit - 1) = 0.
    let non_boolean = ForgedRangeCheckCircuit {
        target: pallas::Base::from(2),
        bit_len: 4,
        override_first_bit: Some(pallas::Base::from(2)),
    };
    let prover =
        MockProver::run(11, &non_boolean, vec![vec![pallas::Base::from(2)]]).expect("mock prover");
    let err = prover
        .verify()
        .expect_err("non-boolean bit must still fail q_range bit*(bit-1)=0");
    println!("CLAIM A sanity (non-boolean bit=2 rejected): {err:?}");
}

#[derive(Clone, Debug)]
struct ForgedDecompAndPackCircuit {
    target_u64: pallas::Base,
    forged_packed: pallas::Base,
    y_odd_value: pallas::Base,
}

impl Circuit<pallas::Base> for ForgedDecompAndPackCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            target_u64: pallas::Base::ZERO,
            forged_packed: pallas::Base::ZERO,
            y_odd_value: pallas::Base::ZERO,
        }
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        AssetOrchardSwapConservationCircuit::configure(meta)
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        AssetOrchardSinsemillaChip::load(config.sinsemilla.clone(), &mut layouter)?;
        let (target_cell, y_cell) = layouter.assign_region(
            || "decomp inputs",
            |mut region| {
                let t = region.assign_advice(
                    || "target",
                    config.advice[0],
                    0,
                    || Value::known(self.target_u64),
                )?;
                let y = region.assign_advice(
                    || "y coord",
                    config.advice[1],
                    0,
                    || Value::known(self.y_odd_value),
                )?;
                Ok((t, y))
            },
        )?;
        layouter.constrain_instance(target_cell.cell(), config.instance, 0)?;

        // Decompose 0x1234_5678 into 64 all-zero bits!
        let forged_bits = assign_forged_range_check_region(
            &mut layouter,
            &config,
            "forged range decomposition (64 bits)",
            target_cell,
            self.target_u64,
            64,
            None,
        )?;
        // Pack those 64 all-zero bits into forged_packed = 0xdead_beef!
        let packed_cell = assign_forged_packed_bit_subpiece_region(
            &mut layouter,
            &config,
            "forged packed bit subpiece (64 bits)",
            &forged_bits,
            self.forged_packed,
        )?;
        layouter.constrain_instance(packed_cell.cell(), config.instance, 1)?;

        // Decompose odd y = 7 (true LSB = 1) into 255 all-zero bits so y_bits[0] = 0!
        let y_bits = assign_forged_range_check_region(
            &mut layouter,
            &config,
            "forged y parity bits (255 bits)",
            y_cell,
            self.y_odd_value,
            255,
            None,
        )?;
        layouter.constrain_instance(y_bits[0].cell(), config.instance, 2)?;
        Ok(())
    }
}

#[test]
fn claim_a_decomposition_and_packed_subpiece_decouple_bits_and_packed_output() {
    let target = pallas::Base::from(0x1234_5678u64);
    let forged_packed = pallas::Base::from(0xdead_beefu64);
    let y_odd = pallas::Base::from(7u64); // true LSB is 1
    let forged_y_lsb = pallas::Base::ZERO; // false LSB = 0

    let circuit = ForgedDecompAndPackCircuit {
        target_u64: target,
        forged_packed,
        y_odd_value: y_odd,
    };
    let prover = MockProver::run(11, &circuit, vec![vec![target, forged_packed, forged_y_lsb]])
        .expect("mock prover");
    let verify_result = prover.verify();
    println!(
        "CLAIM A decomp+pack+y_parity: target=0x12345678 -> all-zero bits -> packed=0xdeadbeef, y=7 -> y_lsb=0 verify={verify_result:?}"
    );
    assert!(
        verify_result.is_ok(),
        "expected under-constrained decomposition/packing to pass, got {verify_result:?}"
    );
}

#[derive(Clone, Debug)]
struct ForgedPricingBindingCircuit {
    base_value: pallas::Base,
    quote_value: pallas::Base,
    numerator: pallas::Base,
    denominator: pallas::Base,
    corrupt_remainder: bool,
}

impl Circuit<pallas::Base> for ForgedPricingBindingCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            base_value: pallas::Base::ZERO,
            quote_value: pallas::Base::ZERO,
            numerator: pallas::Base::ZERO,
            denominator: pallas::Base::ONE,
            corrupt_remainder: false,
        }
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        AssetOrchardSwapConservationCircuit::configure(meta)
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        AssetOrchardSinsemillaChip::load(config.sinsemilla.clone(), &mut layouter)?;
        let tag_lo = pallas::Base::from(1u64);
        let tag_hi = pallas::Base::ZERO;
        let remainder = if self.corrupt_remainder {
            pallas::Base::ZERO
        } else {
            self.base_value * self.numerator - self.quote_value * self.denominator
        };
        let slack = self.denominator - pallas::Base::ONE - remainder;

        let (rem_cell, slack_cell, num_cell, den_cell) = layouter.assign_region(
            || "asset-orchard pricing claim binding (forged)",
            |mut region| {
                config.q_pricing_binding.enable(&mut region, 0)?;
                // Row 0: base_tag_lo, base_tag_hi, quote_tag_lo, quote_tag_hi, base_value, quote_value, numerator, denominator
                region.assign_advice(|| "base_tag_lo", config.advice[0], 0, || Value::known(tag_lo))?;
                region.assign_advice(|| "base_tag_hi", config.advice[1], 0, || Value::known(tag_hi))?;
                region.assign_advice(|| "quote_tag_lo", config.advice[2], 0, || Value::known(tag_lo))?;
                region.assign_advice(|| "quote_tag_hi", config.advice[3], 0, || Value::known(tag_hi))?;
                region.assign_advice(
                    || "base_value",
                    config.advice[4],
                    0,
                    || Value::known(self.base_value),
                )?;
                region.assign_advice(
                    || "quote_value",
                    config.advice[5],
                    0,
                    || Value::known(self.quote_value),
                )?;
                let num_cell = region.assign_advice(
                    || "numerator",
                    config.advice[6],
                    0,
                    || Value::known(self.numerator),
                )?;
                let den_cell = region.assign_advice(
                    || "denominator",
                    config.advice[7],
                    0,
                    || Value::known(self.denominator),
                )?;
                // Row 1: input tags + remainder + slack
                region.assign_advice(|| "in_base_lo", config.advice[0], 1, || Value::known(tag_lo))?;
                region.assign_advice(|| "in_base_hi", config.advice[1], 1, || Value::known(tag_hi))?;
                region.assign_advice(|| "in_quote_lo", config.advice[2], 1, || Value::known(tag_lo))?;
                region.assign_advice(|| "in_quote_hi", config.advice[3], 1, || Value::known(tag_hi))?;
                let rem_cell = region.assign_advice(
                    || "rounding_remainder",
                    config.advice[4],
                    1,
                    || Value::known(remainder),
                )?;
                let slack_cell = region.assign_advice(
                    || "rounding_slack",
                    config.advice[5],
                    1,
                    || Value::known(slack),
                )?;
                Ok((rem_cell, slack_cell, num_cell, den_cell))
            },
        )?;
        layouter.constrain_instance(num_cell.cell(), config.instance, 0)?;
        layouter.constrain_instance(den_cell.cell(), config.instance, 1)?;

        // Two 32-bit q_range checks exactly as in AssetOrchardSwapConservationCircuit:1452-1465
        assign_forged_range_check_region(
            &mut layouter,
            &config,
            "pricing remainder 32-bit range check",
            rem_cell,
            remainder,
            ASSET_ORCHARD_PRICING_ROUNDING_BITS,
            None,
        )?;
        assign_forged_range_check_region(
            &mut layouter,
            &config,
            "pricing slack 32-bit range check",
            slack_cell,
            slack,
            ASSET_ORCHARD_PRICING_ROUNDING_BITS,
            None,
        )?;
        Ok(())
    }
}

#[test]
fn claim_a_pricing_binding_accepts_arbitrary_off_price_private_values() {
    let numerator = pallas::Base::from(9u64);
    let denominator = pallas::Base::from(5u64);
    // Honest quote for base=5 at 9/5 is 9; prover uses quote=999_999 instead!
    let circuit = ForgedPricingBindingCircuit {
        base_value: pallas::Base::from(5u64),
        quote_value: pallas::Base::from(999_999u64),
        numerator,
        denominator,
        corrupt_remainder: false,
    };
    let prover =
        MockProver::run(11, &circuit, vec![vec![numerator, denominator]]).expect("mock prover");
    let verify_result = prover.verify();
    println!(
        "CLAIM A pricing_binding (base=5, quote=999999, ratio=9/5): verify={verify_result:?}"
    );
    assert!(
        verify_result.is_ok(),
        "expected off-price swap to satisfy q_pricing_binding + broken 32-bit q_range, got {verify_result:?}"
    );

    // Sanity check: q_pricing_binding gate IS enabled (rejects mismatched remainder).
    let sanity = ForgedPricingBindingCircuit {
        base_value: pallas::Base::from(5u64),
        quote_value: pallas::Base::from(999_999u64),
        numerator,
        denominator,
        corrupt_remainder: true,
    };
    let sanity_prover =
        MockProver::run(11, &sanity, vec![vec![numerator, denominator]]).expect("mock prover");
    let err = sanity_prover
        .verify()
        .expect_err("corrupted remainder must fail q_pricing_binding");
    println!("CLAIM A pricing_binding sanity (corrupt remainder rejected): {err:?}");
}

fn assign_forged_message_piece_binding_region(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &AssetOrchardMessagePieceConstraintConfig,
    label: &str,
    piece_cell: &AssignedCell<pallas::Base, pallas::Base>,
    forged_piece_value: pallas::Base,
    subpieces: &[(AssignedCell<pallas::Base, pallas::Base>, usize)],
    corrupt_gate_eq: bool,
) -> Result<(), Error> {
    assert!(!subpieces.is_empty());
    let (q_accumulate, piece_col, subpiece_col, acc_col, next_acc_col, weight_col) =
        config.test_columns();
    layouter.assign_region(
        || format!("{label} assigned subpiece binding (forged)"),
        |mut region| {
            let mut bit_offset = 0usize;
            let mut final_accumulator = None;
            for (row, (subpiece_cell_in, num_bits)) in subpieces.iter().enumerate() {
                q_accumulate.enable(&mut region, row)?;
                let weight = two_pow(bit_offset);
                let subpiece_cell = subpiece_cell_in.copy_advice(
                    || "message subpiece",
                    &mut region,
                    subpiece_col,
                    row,
                )?;
                let (acc_val, next_acc_val) = if row + 1 == subpieces.len() {
                    let delta = if corrupt_gate_eq {
                        pallas::Base::ONE
                    } else {
                        pallas::Base::ZERO
                    };
                    let acc = subpiece_cell
                        .value()
                        .copied()
                        .map(|s| forged_piece_value - s * weight + delta);
                    (acc, Value::known(forged_piece_value))
                } else {
                    let next = subpiece_cell.value().copied().map(|s| s * weight);
                    (Value::known(pallas::Base::ZERO), next)
                };
                region.assign_fixed(
                    || "message subpiece weight",
                    weight_col,
                    row,
                    || Value::known(weight),
                )?;
                region.assign_advice(|| "message piece accumulator", acc_col, row, || acc_val)?;
                let next_accumulator = region.assign_advice(
                    || "message piece next accumulator",
                    next_acc_col,
                    row,
                    || next_acc_val,
                )?;
                bit_offset += *num_bits;
                final_accumulator = Some(next_accumulator);
            }
            let final_accumulator = final_accumulator.ok_or(Error::Synthesis)?;
            let copied_piece = piece_cell.copy_advice(
                || "message piece",
                &mut region,
                piece_col,
                subpieces.len(),
            )?;
            region.constrain_equal(final_accumulator.cell(), copied_piece.cell())?;
            Ok(())
        },
    )
}

#[derive(Clone, Debug)]
struct ForgedStandaloneMessagePieceCircuit {
    subpieces: Vec<(pallas::Base, usize)>,
    forged_piece: pallas::Base,
    corrupt_gate_eq: bool,
}

impl Circuit<pallas::Base> for ForgedStandaloneMessagePieceCircuit {
    type Config = AssetOrchardMessagePieceConstraintConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            subpieces: self
                .subpieces
                .iter()
                .map(|(_, b)| (pallas::Base::ZERO, *b))
                .collect(),
            forged_piece: pallas::Base::ZERO,
            corrupt_gate_eq: false,
        }
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        let columns: [Column<Advice>; 4] = std::array::from_fn(|_| meta.advice_column());
        let weight = meta.fixed_column();
        AssetOrchardMessagePieceConstraintConfig::configure(
            meta, columns[0], columns[1], columns[2], columns[3], weight,
        )
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        let (_, piece_col, subpiece_col, _, _, _) = config.test_columns();
        let (piece_cell, assigned_subpieces) = layouter.assign_region(
            || "message accumulator witnesses",
            |mut region| {
                let piece_cell = region.assign_advice(
                    || "message piece",
                    piece_col,
                    0,
                    || Value::known(self.forged_piece),
                )?;
                let subs = self
                    .subpieces
                    .iter()
                    .enumerate()
                    .map(|(row, (value, bits))| {
                        let cell = region.assign_advice(
                            || "assigned subpiece",
                            subpiece_col,
                            row,
                            || Value::known(*value),
                        )?;
                        Ok((cell, *bits))
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                Ok((piece_cell, subs))
            },
        )?;
        assign_forged_message_piece_binding_region(
            &mut layouter,
            &config,
            "standalone q_accumulate",
            &piece_cell,
            self.forged_piece,
            &assigned_subpieces,
            self.corrupt_gate_eq,
        )
    }
}

#[test]
fn claim_b_message_piece_accumulator_accepts_forged_piece_for_single_and_multi_subpieces() {
    // 1-element slice (exact production caller pattern at asset_orchard_circuit.rs:1638 & 1955)
    let single = ForgedStandaloneMessagePieceCircuit {
        subpieces: vec![(pallas::Base::from(0x123u64), 10)],
        forged_piece: pallas::Base::from(0x345u64),
        corrupt_gate_eq: false,
    };
    let prover_single = MockProver::run(4, &single, vec![]).expect("mock prover");
    let res_single = prover_single.verify();
    println!(
        "CLAIM B standalone 1-subpiece (subpiece=0x123, piece=0x345): verify={res_single:?}"
    );
    assert!(
        res_single.is_ok(),
        "expected 1-subpiece q_accumulate to accept forged piece, got {res_single:?}"
    );

    // 3-element slice (exact same inputs as existing test
    // asset_orchard_sinsemilla::tests::assigned_subpiece_accumulator_rejects_wrong_piece_value)
    let honest_packed = pallas::Base::from(0b1010u64)
        + pallas::Base::ONE * two_pow(4)
        + pallas::Base::from(0b10010u64) * two_pow(5);
    let multi = ForgedStandaloneMessagePieceCircuit {
        subpieces: vec![
            (pallas::Base::from(0b1010u64), 4),
            (pallas::Base::ONE, 1),
            (pallas::Base::from(0b10010u64), 5),
        ],
        forged_piece: honest_packed + pallas::Base::ONE,
        corrupt_gate_eq: false,
    };
    let prover_multi = MockProver::run(4, &multi, vec![]).expect("mock prover");
    let res_multi = prover_multi.verify();
    println!(
        "CLAIM B standalone 3-subpieces (exact existing test vector, piece=honest+1): verify={res_multi:?}"
    );
    assert!(
        res_multi.is_ok(),
        "expected 3-subpiece q_accumulate to accept honest+1 piece, got {res_multi:?}"
    );

    // Sanity check: q_accumulate IS enabled and checks next_acc - acc - subpiece * weight = 0.
    let sanity = ForgedStandaloneMessagePieceCircuit {
        subpieces: vec![(pallas::Base::from(0x123u64), 10)],
        forged_piece: pallas::Base::from(0x345u64),
        corrupt_gate_eq: true,
    };
    let sanity_prover = MockProver::run(4, &sanity, vec![]).expect("mock prover");
    let err = sanity_prover
        .verify()
        .expect_err("violated gate polynomial must fail q_accumulate");
    println!("CLAIM B standalone sanity (corrupted row equation rejected): {err:?}");
}

fn host_sinsemilla_hash_10bits(domain_name: &str, word_10bits: u64) -> pallas::Base {
    let bits: Vec<bool> = (0..10).map(|i| ((word_10bits >> i) & 1) == 1).collect();
    let domain = ::sinsemilla::HashDomain::new(&format!("{domain_name}-M"));
    Option::<pallas::Base>::from(domain.hash(bits.into_iter())).expect("host sinsemilla hash")
}

#[derive(Clone, Debug)]
struct ForgedSinsemillaHashProductionCsCircuit {
    honest_subpiece: pallas::Base,
    forged_piece: pallas::Base,
    domain: AssetOrchardHashDomain,
}

impl Circuit<pallas::Base> for ForgedSinsemillaHashProductionCsCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            honest_subpiece: pallas::Base::ZERO,
            forged_piece: pallas::Base::ZERO,
            domain: self.domain,
        }
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        AssetOrchardSwapConservationCircuit::configure(meta)
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        AssetOrchardSinsemillaChip::load(config.sinsemilla.clone(), &mut layouter)?;
        let ecc_chip =
            AssetOrchardEccChip::construct(config.ecc.clone(), CircuitVersion::AnchoredBase);
        let sinsemilla_chip = AssetOrchardSinsemillaChip::construct(config.sinsemilla.clone());

        // Assign the honest packed subpiece (and pin it to public instance row 0).
        let subpiece_cell = layouter.assign_region(
            || "honest packed subpiece",
            |mut region| {
                region.assign_advice(
                    || "honest subpiece",
                    config.advice[3],
                    0,
                    || Value::known(self.honest_subpiece),
                )
            },
        )?;
        layouter.constrain_instance(subpiece_cell.cell(), config.instance, 0)?;

        // Witness a DIFFERENT Sinsemilla MessagePiece (1 word = 10 bits).
        let piece = MessagePiece::from_field_elem(
            sinsemilla_chip.clone(),
            layouter.namespace(|| "forged sinsemilla message piece"),
            Value::known(self.forged_piece),
            1,
        )?;
        let piece_cell = piece.inner().cell_value();

        // Satisfy production q_accumulate binding with 1-element slice [subpiece_cell].
        assign_forged_message_piece_binding_region(
            &mut layouter,
            &config.message_piece,
            "production cs sinsemilla message piece",
            &piece_cell,
            self.forged_piece,
            &[(subpiece_cell, 10)],
            false,
        )?;

        // Feed the forged MessagePiece into full Sinsemilla HashDomain::hash (the exact
        // message-hashing + 10-bit lookup range-check core called by CommitDomain::short_commit).
        let message = Message::from_pieces(sinsemilla_chip.clone(), vec![piece]);
        let domain = HashDomain::new(sinsemilla_chip, ecc_chip, &self.domain);
        let (digest_x, _) =
            domain.hash(layouter.namespace(|| "sinsemilla hash"), message)?;
        layouter.constrain_instance(digest_x.inner().cell(), config.instance, 1)?;
        Ok(())
    }
}

#[test]
fn claim_b_sinsemilla_note_commit_and_commit_ivk_accept_forged_piece_under_production_cs() {
    let honest_word: u64 = 0b01_0101_0101; // 341
    let forged_word: u64 = 0b10_1010_1010; // 682 != 341

    for (label, domain_enum, domain_str) in [
        (
            "NoteCommit",
            AssetOrchardHashDomain::NoteCommit,
            ASSET_ORCHARD_NOTE_COMMIT_DOMAIN_V1,
        ),
        (
            "CommitIvk",
            AssetOrchardHashDomain::CommitIvk,
            "z.cash:Orchard-CommitIvk",
        ),
    ] {
        let honest_hash = host_sinsemilla_hash_10bits(domain_str, honest_word);
        let forged_hash = host_sinsemilla_hash_10bits(domain_str, forged_word);
        assert_ne!(honest_hash, forged_hash);

        let circuit = ForgedSinsemillaHashProductionCsCircuit {
            honest_subpiece: pallas::Base::from(honest_word),
            forged_piece: pallas::Base::from(forged_word),
            domain: domain_enum,
        };
        let prover = MockProver::run(
            11,
            &circuit,
            vec![vec![pallas::Base::from(honest_word), forged_hash]],
        )
        .expect("mock prover");
        let verify_result = prover.verify();
        println!(
            "CLAIM B full Sinsemilla {label} under production CS (honest_subpiece={honest_word}, forged_piece={forged_word}): verify={verify_result:?}"
        );
        assert!(
            verify_result.is_ok(),
            "expected Sinsemilla {label} under production CS to accept forged piece, got {verify_result:?}"
        );
    }

    // Precision check: Sinsemilla's own lookup table DOES enforce piece < 2^(10 * num_words),
    // so forged_piece = 1024 (11 bits) for a 1-word piece MUST be rejected by Sinsemilla's lookup.
    let oob_circuit = ForgedSinsemillaHashProductionCsCircuit {
        honest_subpiece: pallas::Base::from(honest_word),
        forged_piece: pallas::Base::from(1024u64),
        domain: AssetOrchardHashDomain::NoteCommit,
    };
    let oob_hash = host_sinsemilla_hash_10bits(ASSET_ORCHARD_NOTE_COMMIT_DOMAIN_V1, 0);
    let oob_prover = MockProver::run(
        11,
        &oob_circuit,
        vec![vec![pallas::Base::from(honest_word), oob_hash]],
    )
    .expect("mock prover");
    let oob_err = oob_prover
        .verify()
        .expect_err("Sinsemilla lookup table must reject 11-bit piece in 1-word slot");
    println!("CLAIM B Sinsemilla word-range check sanity (1024 rejected by lookup): {oob_err:?}");
}

#[derive(Clone, Debug)]
struct FixedRangeAndAccumConfig {
    advice: [Column<Advice>; 4],
    fixed: Column<Fixed>,
    q_range: Selector,
    q_accum: Selector,
}

#[derive(Clone, Debug)]
struct FixedGadgetTestCircuit {
    // Test Claim A fix: 8-bit range check with constant-0 init and Rotation::next() chaining
    range_target: pallas::Base,
    forge_range: bool,
    // Test Claim B fix: 3-subpiece accumulator with constant-0 init and Rotation::next() chaining
    subpieces: Vec<(pallas::Base, usize)>,
    piece: pallas::Base,
    forge_accum: bool,
}

impl Circuit<pallas::Base> for FixedGadgetTestCircuit {
    type Config = FixedRangeAndAccumConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            range_target: pallas::Base::ZERO,
            forge_range: false,
            subpieces: self
                .subpieces
                .iter()
                .map(|(_, b)| (pallas::Base::ZERO, *b))
                .collect(),
            piece: pallas::Base::ZERO,
            forge_accum: false,
        }
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        let advice: [Column<Advice>; 4] = std::array::from_fn(|_| meta.advice_column());
        for col in advice {
            meta.enable_equality(col);
        }
        let fixed = meta.fixed_column();
        let constants = meta.fixed_column();
        meta.enable_constant(constants);
        let q_range = meta.selector();
        let q_accum = meta.selector();

        meta.create_gate("fixed bit range accumulator", |meta| {
            let q = meta.query_selector(q_range);
            let bit = meta.query_advice(advice[0], Rotation::cur());
            let acc_cur = meta.query_advice(advice[1], Rotation::cur());
            let acc_next = meta.query_advice(advice[1], Rotation::next());
            let weight = meta.query_fixed(fixed);
            let one = Expression::Constant(pallas::Base::ONE);
            vec![
                q.clone() * bit.clone() * (bit - one),
                q * (acc_next - acc_cur - meta.query_advice(advice[0], Rotation::cur()) * weight),
            ]
        });

        meta.create_gate("fixed message piece accumulator", |meta| {
            let q = meta.query_selector(q_accum);
            let subpiece = meta.query_advice(advice[0], Rotation::cur());
            let acc_cur = meta.query_advice(advice[1], Rotation::cur());
            let acc_next = meta.query_advice(advice[1], Rotation::next());
            let weight = meta.query_fixed(fixed);
            vec![q * (acc_next - acc_cur - subpiece * weight)]
        });

        FixedRangeAndAccumConfig {
            advice,
            fixed,
            q_range,
            q_accum,
        }
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        // 1. Fixed 8-bit range check
        let target_cell = layouter.assign_region(
            || "fixed range target",
            |mut region| {
                region.assign_advice(
                    || "target",
                    config.advice[2],
                    0,
                    || Value::known(self.range_target),
                )
            },
        )?;
        layouter.assign_region(
            || "fixed range check",
            |mut region| {
                let acc0 = region.assign_advice_from_constant(
                    || "acc_0 = 0",
                    config.advice[1],
                    0,
                    pallas::Base::ZERO,
                )?;
                let mut acc_val = acc0.value().copied();
                let mut last_acc = acc0;
                for i in 0..8usize {
                    config.q_range.enable(&mut region, i)?;
                    let w = two_pow(i);
                    region.assign_fixed(|| "weight", config.fixed, i, || Value::known(w))?;
                    let bit = if self.forge_range {
                        pallas::Base::ZERO
                    } else {
                        let bytes = self.range_target.to_repr();
                        pallas::Base::from(((bytes[i / 8] >> (i % 8)) & 1) as u64)
                    };
                    region.assign_advice(|| "bit", config.advice[0], i, || Value::known(bit))?;
                    let next_val = if self.forge_range && i == 7 {
                        Value::known(self.range_target)
                    } else {
                        acc_val.map(|a| a + bit * w)
                    };
                    last_acc = region.assign_advice(
                        || "acc_next",
                        config.advice[1],
                        i + 1,
                        || next_val,
                    )?;
                    acc_val = next_val;
                }
                region.constrain_equal(last_acc.cell(), target_cell.cell())?;
                Ok(())
            },
        )?;

        // 2. Fixed message piece accumulator
        let (piece_cell, sub_cells) = layouter.assign_region(
            || "fixed accum inputs",
            |mut region| {
                let p = region.assign_advice(
                    || "piece",
                    config.advice[2],
                    0,
                    || Value::known(self.piece),
                )?;
                let mut subs = Vec::new();
                for (row, (val, bits)) in self.subpieces.iter().enumerate() {
                    let c = region.assign_advice(
                        || "subpiece",
                        config.advice[3],
                        row,
                        || Value::known(*val),
                    )?;
                    subs.push((c, *bits));
                }
                Ok((p, subs))
            },
        )?;
        layouter.assign_region(
            || "fixed message piece accum",
            |mut region| {
                let acc0 = region.assign_advice_from_constant(
                    || "acc_0 = 0",
                    config.advice[1],
                    0,
                    pallas::Base::ZERO,
                )?;
                let mut acc_val = acc0.value().copied();
                let mut last_acc = acc0;
                let mut offset = 0usize;
                for (row, (sub_cell, num_bits)) in sub_cells.iter().enumerate() {
                    config.q_accum.enable(&mut region, row)?;
                    let w = two_pow(offset);
                    region.assign_fixed(|| "weight", config.fixed, row, || Value::known(w))?;
                    let copied =
                        sub_cell.copy_advice(|| "subpiece", &mut region, config.advice[0], row)?;
                    let next_val = if self.forge_accum && row + 1 == sub_cells.len() {
                        Value::known(self.piece)
                    } else {
                        acc_val
                            .zip(copied.value().copied())
                            .map(|(a, s)| a + s * w)
                    };
                    last_acc = region.assign_advice(
                        || "acc_next",
                        config.advice[1],
                        row + 1,
                        || next_val,
                    )?;
                    acc_val = next_val;
                    offset += *num_bits;
                }
                region.constrain_equal(last_acc.cell(), piece_cell.cell())?;
                Ok(())
            },
        )?;
        Ok(())
    }
}

#[test]
fn proposed_fixes_accept_honest_and_reject_forged_witnesses() {
    let subpieces = vec![
        (pallas::Base::from(0b1010u64), 4),
        (pallas::Base::ONE, 1),
        (pallas::Base::from(0b10010u64), 5),
    ];
    let honest_piece = pallas::Base::from(0b1010u64)
        + pallas::Base::ONE * two_pow(4)
        + pallas::Base::from(0b10010u64) * two_pow(5);

    let honest = FixedGadgetTestCircuit {
        range_target: pallas::Base::from(200u64),
        forge_range: false,
        subpieces: subpieces.clone(),
        piece: honest_piece,
        forge_accum: false,
    };
    MockProver::run(6, &honest, vec![])
        .expect("prover")
        .assert_satisfied();

    let forged_range = FixedGadgetTestCircuit {
        range_target: pallas::Base::from(256u64), // 2^8, outside 8-bit range
        forge_range: true,
        subpieces: subpieces.clone(),
        piece: honest_piece,
        forge_accum: false,
    };
    let range_err = MockProver::run(6, &forged_range, vec![])
        .expect("prover")
        .verify()
        .expect_err("fixed range gate must reject 256 for 8-bit check");
    println!("FIX CHECK A (256 rejected for 8-bit check): {range_err:?}");

    let forged_accum = FixedGadgetTestCircuit {
        range_target: pallas::Base::from(200u64),
        forge_range: false,
        subpieces,
        piece: honest_piece + pallas::Base::ONE,
        forge_accum: true,
    };
    let accum_err = MockProver::run(6, &forged_accum, vec![])
        .expect("prover")
        .verify()
        .expect_err("fixed accum gate must reject forged piece");
    println!("FIX CHECK B (honest+1 rejected): {accum_err:?}");
}
