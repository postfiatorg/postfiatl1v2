use super::*;
use crate::asset_orchard::ASSET_ORCHARD_NOTE_COMMIT_DOMAIN_V1;
use crate::asset_orchard_sinsemilla::{
    AssetOrchardHashDomain, AssetOrchardMessagePieceConstraintConfig,
};
use halo2_gadgets::sinsemilla::{HashDomain, Message, MessagePiece};
use halo2_proofs::dev::MockProver;

// ============================================================================
// Turned-around Claim A tests: range check, decomposition, packing, pricing
// ============================================================================

#[derive(Clone, Debug)]
struct RangeCheckProductionCsCircuit {
    target: pallas::Base,
    bit_len: usize,
}

impl Circuit<pallas::Base> for RangeCheckProductionCsCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            target: pallas::Base::ZERO,
            bit_len: self.bit_len,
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
        synthesize_range_check(&mut layouter, &config, target_cell, self.bit_len)
    }
}

#[derive(Clone, Copy, Debug)]
enum QRangeTamper {
    None,
    /// Attempt the original Claim A exploit: leave bits at 0 and set the final
    /// accumulator row to `target` without matching the preceding running sum.
    ForgeFinalAccumulator,
    /// Tamper `acc_0` from 0 to 1 (must fail the constant-0 constraint).
    NonZeroInitAcc,
    /// Tamper an intermediate running accumulator cell `acc_1` by +1.
    IntermediateAcc,
    /// Tamper bit 0 to non-boolean value `2`.
    NonBooleanBit,
    /// Flip bit 0 without updating the accumulator chain.
    FlipBit0,
}

#[derive(Clone, Debug)]
struct QRangeAdversarialCircuit {
    target: pallas::Base,
    bit_len: usize,
    tamper: QRangeTamper,
}

impl Circuit<pallas::Base> for QRangeAdversarialCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            target: pallas::Base::ZERO,
            bit_len: self.bit_len,
            tamper: QRangeTamper::None,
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
            || "q_range target",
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

        layouter.assign_region(
            || "q_range adversarial test",
            |mut region| {
                let init_val = match self.tamper {
                    QRangeTamper::NonZeroInitAcc => pallas::Base::ONE,
                    _ => pallas::Base::ZERO,
                };
                // Always attach the production constant-0 constraint on row 0.
                let acc0 = region.assign_advice(
                    || "acc_0",
                    config.advice[1],
                    0,
                    || Value::known(init_val),
                )?;
                region.constrain_constant(acc0.cell(), pallas::Base::ZERO)?;

                let mut acc_val = init_val;
                let mut last_acc = acc0;
                for bit_index in 0..self.bit_len {
                    config.q_range.enable(&mut region, bit_index)?;
                    let weight = two_pow(bit_index);
                    region.assign_fixed(
                        || "weight",
                        config.fixed[0],
                        bit_index,
                        || Value::known(weight),
                    )?;
                    let honest_bit = {
                        let bytes = self.target.to_repr();
                        pallas::Base::from(((bytes[bit_index / 8] >> (bit_index % 8)) & 1) as u64)
                    };
                    let bit_val = match self.tamper {
                        QRangeTamper::ForgeFinalAccumulator => pallas::Base::ZERO,
                        QRangeTamper::NonBooleanBit if bit_index == 0 => pallas::Base::from(2u64),
                        QRangeTamper::FlipBit0 if bit_index == 0 => pallas::Base::ONE - honest_bit,
                        _ => honest_bit,
                    };
                    region.assign_advice(
                        || "bit",
                        config.advice[0],
                        bit_index,
                        || Value::known(bit_val),
                    )?;
                    let next_acc_val = match self.tamper {
                        QRangeTamper::ForgeFinalAccumulator if bit_index + 1 == self.bit_len => {
                            self.target
                        }
                        QRangeTamper::IntermediateAcc if bit_index == 0 => {
                            acc_val + bit_val * weight + pallas::Base::ONE
                        }
                        QRangeTamper::FlipBit0 if bit_index == 0 => {
                            // Keep honest accumulator despite flipped bit_0.
                            acc_val + honest_bit * weight
                        }
                        _ => acc_val + bit_val * weight,
                    };
                    last_acc = region.assign_advice(
                        || "acc_next",
                        config.advice[1],
                        bit_index + 1,
                        || Value::known(next_acc_val),
                    )?;
                    acc_val = next_acc_val;
                }
                region.constrain_equal(last_acc.cell(), target_cell.cell())?;
                Ok(())
            },
        )
    }
}

#[test]
fn claim_a_range_check_rejects_out_of_range_and_accepts_honest_under_production_cs() {
    let honest_cases = [
        ("64-bit max (2^64 - 1)", 64usize, pallas::Base::from(u64::MAX)),
        ("64-bit zero", 64, pallas::Base::ZERO),
        (
            "128-bit max (2^128 - 1)",
            128,
            pallas::Base::from_u128(u128::MAX),
        ),
        ("32-bit max (2^32 - 1)", 32, pallas::Base::from(u32::MAX as u64)),
        ("1-bit max (1)", 1, pallas::Base::ONE),
    ];
    for (name, bit_len, target) in honest_cases {
        let circuit = RangeCheckProductionCsCircuit { target, bit_len };
        MockProver::run(11, &circuit, vec![vec![target]])
            .expect("mock prover")
            .assert_satisfied();
        println!("CLAIM A range_check honest [{name}]: accepted");
    }

    let out_of_range_cases = [
        (
            "64-bit target = 2^64",
            64usize,
            pallas::Base::from_u128(1u128 << 64),
        ),
        ("64-bit target = p - 1 (-1)", 64, -pallas::Base::ONE),
        ("128-bit target = 2^128", 128, two_pow(128)),
        ("128-bit target = p - 1 (-1)", 128, -pallas::Base::ONE),
        ("32-bit target = 2^32", 32, pallas::Base::from(1u64 << 32)),
        ("32-bit target = p - 1 (-1)", 32, -pallas::Base::ONE),
        ("1-bit target = 2", 1, pallas::Base::from(2u64)),
        ("1-bit target = 42", 1, pallas::Base::from(42u64)),
    ];
    for (name, bit_len, target) in out_of_range_cases {
        let circuit = RangeCheckProductionCsCircuit { target, bit_len };
        let err = MockProver::run(11, &circuit, vec![vec![target]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("range check must refuse {name}"));
        println!("CLAIM A range_check refused [{name}]: {err:?}");
    }

    // Direct q_range gate adversarial tests (honest passes; every single-cell tamper fails).
    let honest_q_range = QRangeAdversarialCircuit {
        target: pallas::Base::from(0x5au64),
        bit_len: 8,
        tamper: QRangeTamper::None,
    };
    MockProver::run(11, &honest_q_range, vec![vec![pallas::Base::from(0x5au64)]])
        .expect("mock prover")
        .assert_satisfied();

    for (label, target, bit_len, tamper) in [
        (
            "forged final accumulator (2^8)",
            pallas::Base::from(256u64),
            8usize,
            QRangeTamper::ForgeFinalAccumulator,
        ),
        (
            "forged final accumulator (p-1)",
            -pallas::Base::ONE,
            8,
            QRangeTamper::ForgeFinalAccumulator,
        ),
        (
            "non-zero acc_0",
            pallas::Base::from(0x5au64),
            8,
            QRangeTamper::NonZeroInitAcc,
        ),
        (
            "tampered intermediate acc_1",
            pallas::Base::from(0x5au64),
            8,
            QRangeTamper::IntermediateAcc,
        ),
        (
            "non-boolean bit=2",
            pallas::Base::from(2u64),
            8,
            QRangeTamper::NonBooleanBit,
        ),
        (
            "flipped bit_0",
            pallas::Base::from(0x5au64),
            8,
            QRangeTamper::FlipBit0,
        ),
    ] {
        let circuit = QRangeAdversarialCircuit {
            target,
            bit_len,
            tamper,
        };
        let err = MockProver::run(11, &circuit, vec![vec![target]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("q_range must refuse {label}"));
        println!("CLAIM A q_range tamper refused [{label}]: {err:?}");
    }
}

#[derive(Clone, Copy, Debug)]
enum DecompPackTamper {
    Honest,
    ForgeDecompAllZeroBits,
    ForgePackedOutput,
    ForgeYParityLsb,
}

#[derive(Clone, Debug)]
struct DecompAndPackCircuit {
    target_u64: pallas::Base,
    forged_packed: pallas::Base,
    y_odd_value: pallas::Base,
    tamper: DecompPackTamper,
}

impl Circuit<pallas::Base> for DecompAndPackCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            target_u64: pallas::Base::ZERO,
            forged_packed: pallas::Base::ZERO,
            y_odd_value: pallas::Base::ZERO,
            tamper: DecompPackTamper::Honest,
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

        let decomp_witness = match self.tamper {
            DecompPackTamper::ForgeDecompAllZeroBits => pallas::Base::ZERO,
            _ => self.target_u64,
        };
        let bits = synthesize_range_decomposition(
            &mut layouter,
            &config,
            "64-bit decomposition".to_string(),
            target_cell,
            Value::known(decomp_witness),
            64,
        )?;

        let packed_cell = match self.tamper {
            DecompPackTamper::ForgePackedOutput => layouter.assign_region(
                || "forged packed bit subpiece",
                |mut region| {
                    let mut acc = region.assign_advice_from_constant(
                        || "acc_0 = 0",
                        config.advice[1],
                        0,
                        pallas::Base::ZERO,
                    )?;
                    let mut acc_val = Value::known(pallas::Base::ZERO);
                    for (bit_index, bit) in bits.iter().enumerate() {
                        config.q_range.enable(&mut region, bit_index)?;
                        let weight = two_pow(bit_index);
                        let bit_cell = bit.copy_advice(
                            || "bit",
                            &mut region,
                            config.advice[0],
                            bit_index,
                        )?;
                        region.assign_fixed(
                            || "weight",
                            config.fixed[0],
                            bit_index,
                            || Value::known(weight),
                        )?;
                        let next_val = if bit_index + 1 == bits.len() {
                            Value::known(self.forged_packed)
                        } else {
                            acc_val
                                .zip(bit_cell.value().copied())
                                .map(|(a, b)| a + b * weight)
                        };
                        acc = region.assign_advice(
                            || "acc_next",
                            config.advice[1],
                            bit_index + 1,
                            || next_val,
                        )?;
                        acc_val = next_val;
                    }
                    Ok(acc)
                },
            )?,
            _ => synthesize_packed_bit_subpiece(&mut layouter, &config, "64-bit pack", &bits)?
                .inner()
                .clone(),
        };
        layouter.constrain_instance(packed_cell.cell(), config.instance, 1)?;

        let y_witness = match self.tamper {
            DecompPackTamper::ForgeYParityLsb => self.y_odd_value - pallas::Base::ONE,
            _ => self.y_odd_value,
        };
        let y_bits = synthesize_range_decomposition(
            &mut layouter,
            &config,
            "y parity 255-bit decomposition".to_string(),
            y_cell,
            Value::known(y_witness),
            255,
        )?;
        layouter.constrain_instance(y_bits[0].cell(), config.instance, 2)?;
        Ok(())
    }
}

#[test]
fn claim_a_decomposition_and_packed_subpiece_reject_forged_and_accept_honest() {
    let target = pallas::Base::from(0x1234_5678u64);
    let forged_packed = pallas::Base::from(0xdead_beefu64);
    let y_odd = pallas::Base::from(7u64);

    // Honest witness accepted.
    let honest = DecompAndPackCircuit {
        target_u64: target,
        forged_packed,
        y_odd_value: y_odd,
        tamper: DecompPackTamper::Honest,
    };
    MockProver::run(11, &honest, vec![vec![target, target, pallas::Base::ONE]])
        .expect("mock prover")
        .assert_satisfied();
    println!("CLAIM A decomp+pack+y_parity honest: accepted");

    // Dishonest witnesses refused.
    for (label, tamper, expected_packed, expected_lsb) in [
        (
            "all-zero bits for 0x12345678",
            DecompPackTamper::ForgeDecompAllZeroBits,
            pallas::Base::ZERO,
            pallas::Base::ONE,
        ),
        (
            "forged packed=0xdeadbeef from honest bits",
            DecompPackTamper::ForgePackedOutput,
            forged_packed,
            pallas::Base::ONE,
        ),
        (
            "wrong parity y_lsb=0 for y=7",
            DecompPackTamper::ForgeYParityLsb,
            target,
            pallas::Base::ZERO,
        ),
    ] {
        let circuit = DecompAndPackCircuit {
            target_u64: target,
            forged_packed,
            y_odd_value: y_odd,
            tamper,
        };
        let err = MockProver::run(11, &circuit, vec![vec![target, expected_packed, expected_lsb]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("fixed decomposition/packing must refuse {label}"));
        println!("CLAIM A decomp+pack refused [{label}]: {err:?}");
    }
}

#[derive(Clone, Debug)]
struct PricingBindingProductionCsCircuit {
    base_value: pallas::Base,
    quote_value: pallas::Base,
    numerator: pallas::Base,
    denominator: pallas::Base,
    tamper_cell: Option<usize>,
}

impl Circuit<pallas::Base> for PricingBindingProductionCsCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            base_value: pallas::Base::ZERO,
            quote_value: pallas::Base::ZERO,
            numerator: pallas::Base::ZERO,
            denominator: pallas::Base::ONE,
            tamper_cell: None,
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
        let tag_hi = pallas::Base::from(2u64);
        let q_tag_lo = pallas::Base::from(3u64);
        let q_tag_hi = pallas::Base::from(4u64);
        let remainder = self.base_value * self.numerator - self.quote_value * self.denominator;
        let slack = self.denominator - pallas::Base::ONE - remainder;

        let mut row0 = [
            tag_lo,
            tag_hi,
            q_tag_lo,
            q_tag_hi,
            self.base_value,
            self.quote_value,
            self.numerator,
            self.denominator,
        ];
        let mut row1 = [tag_lo, tag_hi, q_tag_lo, q_tag_hi, remainder, slack];
        if let Some(idx) = self.tamper_cell {
            if idx < 8 {
                row0[idx] += pallas::Base::ONE;
            } else {
                row1[idx - 8] += pallas::Base::ONE;
            }
        }

        let (rem_cell, slack_cell, num_cell, den_cell) = layouter.assign_region(
            || "asset-orchard pricing claim binding (adversarial)",
            |mut region| {
                config.q_pricing_binding.enable(&mut region, 0)?;
                for col in 0..6 {
                    region.assign_advice(
                        || format!("row0_{col}"),
                        config.advice[col],
                        0,
                        || Value::known(row0[col]),
                    )?;
                }
                let num_cell = region.assign_advice(
                    || "numerator",
                    config.advice[6],
                    0,
                    || Value::known(row0[6]),
                )?;
                let den_cell = region.assign_advice(
                    || "denominator",
                    config.advice[7],
                    0,
                    || Value::known(row0[7]),
                )?;
                for col in 0..4 {
                    region.assign_advice(
                        || format!("row1_{col}"),
                        config.advice[col],
                        1,
                        || Value::known(row1[col]),
                    )?;
                }
                let rem_cell = region.assign_advice(
                    || "rounding_remainder",
                    config.advice[4],
                    1,
                    || Value::known(row1[4]),
                )?;
                let slack_cell = region.assign_advice(
                    || "rounding_slack",
                    config.advice[5],
                    1,
                    || Value::known(row1[5]),
                )?;
                Ok((rem_cell, slack_cell, num_cell, den_cell))
            },
        )?;
        layouter.constrain_instance(num_cell.cell(), config.instance, 0)?;
        layouter.constrain_instance(den_cell.cell(), config.instance, 1)?;

        synthesize_range_check(
            &mut layouter,
            &config,
            rem_cell,
            ASSET_ORCHARD_PRICING_ROUNDING_BITS,
        )?;
        synthesize_range_check(
            &mut layouter,
            &config,
            slack_cell,
            ASSET_ORCHARD_PRICING_ROUNDING_BITS,
        )?;
        Ok(())
    }
}

#[test]
fn claim_a_pricing_binding_rejects_off_price_and_single_cell_tampers_and_accepts_honest() {
    let numerator = pallas::Base::from(9u64);
    let denominator = pallas::Base::from(5u64);

    // Honest: base=5, ratio=9/5 -> floor(45/5) = 9 (rem=0, slack=4).
    let honest = PricingBindingProductionCsCircuit {
        base_value: pallas::Base::from(5u64),
        quote_value: pallas::Base::from(9u64),
        numerator,
        denominator,
        tamper_cell: None,
    };
    MockProver::run(11, &honest, vec![vec![numerator, denominator]])
        .expect("mock prover")
        .assert_satisfied();
    println!("CLAIM A pricing_binding honest (base=5, quote=9, ratio=9/5): accepted");

    // Dishonest off-price quote values (including original exploit quote=999_999 and off-by-1).
    for (label, quote) in [
        ("original exploit quote=999999", 999_999u64),
        ("quote too high by 1 (10)", 10u64),
        ("quote too low by 1 (8)", 8u64),
    ] {
        let forged = PricingBindingProductionCsCircuit {
            base_value: pallas::Base::from(5u64),
            quote_value: pallas::Base::from(quote),
            numerator,
            denominator,
            tamper_cell: None,
        };
        let err = MockProver::run(11, &forged, vec![vec![numerator, denominator]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("pricing_binding must refuse {label}"));
        println!("CLAIM A pricing_binding refused [{label}]: {err:?}");
    }

    // Single-cell tamper test across all 14 cells of q_pricing_binding.
    let cell_names = [
        "base_tag_lo",
        "base_tag_hi",
        "quote_tag_lo",
        "quote_tag_hi",
        "base_value",
        "quote_value",
        "numerator",
        "denominator",
        "input_base_lo",
        "input_base_hi",
        "input_quote_lo",
        "input_quote_hi",
        "rounding_remainder",
        "rounding_slack",
    ];
    for (idx, name) in cell_names.iter().enumerate() {
        let tampered = PricingBindingProductionCsCircuit {
            base_value: pallas::Base::from(5u64),
            quote_value: pallas::Base::from(9u64),
            numerator,
            denominator,
            tamper_cell: Some(idx),
        };
        let num_pub = if idx == 6 {
            numerator + pallas::Base::ONE
        } else {
            numerator
        };
        let den_pub = if idx == 7 {
            denominator + pallas::Base::ONE
        } else {
            denominator
        };
        let err = MockProver::run(11, &tampered, vec![vec![num_pub, den_pub]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("q_pricing_binding must refuse tampered {name}"));
        println!("GATE TEST q_pricing_binding tamper refused [{name}]: {err:?}");
    }
}

// ============================================================================
// Turned-around Claim B tests: q_accumulate & Sinsemilla NoteCommit/CommitIvk
// ============================================================================

#[derive(Clone, Copy, Debug)]
enum QAccumulateTamper {
    Honest,
    ForgeFinalAccumulator,
    NonZeroInitAcc,
    IntermediateAcc,
    TamperSubpiece0,
}

fn assign_message_piece_binding_with_tamper(
    layouter: &mut impl Layouter<pallas::Base>,
    config: &AssetOrchardMessagePieceConstraintConfig,
    label: &str,
    piece_cell: &AssignedCell<pallas::Base, pallas::Base>,
    piece_value: pallas::Base,
    subpieces: &[(AssignedCell<pallas::Base, pallas::Base>, usize)],
    tamper: QAccumulateTamper,
) -> Result<(), Error> {
    assert!(!subpieces.is_empty());
    let (q_accumulate, piece_col, subpiece_col, acc_col, weight_col) = config.test_columns();
    layouter.assign_region(
        || format!("{label} assigned subpiece binding"),
        |mut region| {
            let init_val = match tamper {
                QAccumulateTamper::NonZeroInitAcc => pallas::Base::ONE,
                _ => pallas::Base::ZERO,
            };
            let mut acc_cell = region.assign_advice(
                || "message piece acc_0",
                acc_col,
                0,
                || Value::known(init_val),
            )?;
            region.constrain_constant(acc_cell.cell(), pallas::Base::ZERO)?;
            let mut acc_val = Value::known(init_val);
            let mut bit_offset = 0usize;

            for (row, (subpiece_cell_in, num_bits)) in subpieces.iter().enumerate() {
                q_accumulate.enable(&mut region, row)?;
                let weight = two_pow(bit_offset);
                let subpiece_cell = if matches!(tamper, QAccumulateTamper::TamperSubpiece0)
                    && row == 0
                {
                    let tampered = region.assign_advice(
                        || "tampered subpiece",
                        subpiece_col,
                        row,
                        || subpiece_cell_in.value().copied().map(|v| v + pallas::Base::ONE),
                    )?;
                    // Deliberately keep copy constraint to verify copy/gate rejects mismatch.
                    region.constrain_equal(tampered.cell(), subpiece_cell_in.cell())?;
                    tampered
                } else {
                    subpiece_cell_in.copy_advice(
                        || "message subpiece",
                        &mut region,
                        subpiece_col,
                        row,
                    )?
                };
                region.assign_fixed(
                    || "message subpiece weight",
                    weight_col,
                    row,
                    || Value::known(weight),
                )?;
                let next_acc_val = match tamper {
                    QAccumulateTamper::ForgeFinalAccumulator if row + 1 == subpieces.len() => {
                        Value::known(piece_value)
                    }
                    QAccumulateTamper::IntermediateAcc if row == 0 => acc_val
                        .zip(subpiece_cell.value().copied())
                        .map(|(a, s)| a + s * weight + pallas::Base::ONE),
                    _ => acc_val
                        .zip(subpiece_cell.value().copied())
                        .map(|(a, s)| a + s * weight),
                };
                acc_cell = region.assign_advice(
                    || "message piece next accumulator",
                    acc_col,
                    row + 1,
                    || next_acc_val,
                )?;
                acc_val = next_acc_val;
                bit_offset += *num_bits;
            }
            let copied_piece = piece_cell.copy_advice(
                || "message piece",
                &mut region,
                piece_col,
                subpieces.len(),
            )?;
            region.constrain_equal(acc_cell.cell(), copied_piece.cell())?;
            Ok(())
        },
    )
}

#[derive(Clone, Debug)]
struct StandaloneMessagePieceCircuit {
    subpieces: Vec<(pallas::Base, usize)>,
    piece: pallas::Base,
    tamper: QAccumulateTamper,
}

impl Circuit<pallas::Base> for StandaloneMessagePieceCircuit {
    type Config = AssetOrchardMessagePieceConstraintConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            subpieces: self
                .subpieces
                .iter()
                .map(|(_, b)| (pallas::Base::ZERO, *b))
                .collect(),
            piece: pallas::Base::ZERO,
            tamper: QAccumulateTamper::Honest,
        }
    }

    fn configure(meta: &mut ConstraintSystem<pallas::Base>) -> Self::Config {
        let constants = meta.fixed_column();
        meta.enable_constant(constants);
        let columns: [Column<Advice>; 3] = std::array::from_fn(|_| meta.advice_column());
        let weight = meta.fixed_column();
        AssetOrchardMessagePieceConstraintConfig::configure(
            meta, columns[0], columns[1], columns[2], weight,
        )
    }

    fn synthesize(
        &self,
        config: Self::Config,
        mut layouter: impl Layouter<pallas::Base>,
    ) -> Result<(), Error> {
        let (_, piece_col, subpiece_col, _, _) = config.test_columns();
        let (piece_cell, assigned_subpieces) = layouter.assign_region(
            || "message accumulator witnesses",
            |mut region| {
                let piece_cell = region.assign_advice(
                    || "message piece",
                    piece_col,
                    0,
                    || Value::known(self.piece),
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
        assign_message_piece_binding_with_tamper(
            &mut layouter,
            &config,
            "standalone q_accumulate",
            &piece_cell,
            self.piece,
            &assigned_subpieces,
            self.tamper,
        )
    }
}

#[test]
fn claim_b_message_piece_accumulator_rejects_forged_and_accepts_honest() {
    // 1-subpiece honest accepted.
    let single_honest = StandaloneMessagePieceCircuit {
        subpieces: vec![(pallas::Base::from(0x123u64), 10)],
        piece: pallas::Base::from(0x123u64),
        tamper: QAccumulateTamper::Honest,
    };
    MockProver::run(4, &single_honest, vec![])
        .expect("mock prover")
        .assert_satisfied();

    // 1-subpiece forged piece refused.
    let single_forged = StandaloneMessagePieceCircuit {
        subpieces: vec![(pallas::Base::from(0x123u64), 10)],
        piece: pallas::Base::from(0x345u64),
        tamper: QAccumulateTamper::ForgeFinalAccumulator,
    };
    let err = MockProver::run(4, &single_forged, vec![])
        .expect("mock prover")
        .verify()
        .expect_err("fixed 1-subpiece q_accumulate must refuse forged piece");
    println!("CLAIM B standalone 1-subpiece forged refused: {err:?}");

    // 3-subpiece honest accepted.
    let honest_packed = pallas::Base::from(0b1010u64)
        + pallas::Base::ONE * two_pow(4)
        + pallas::Base::from(0b10010u64) * two_pow(5);
    let multi_subpieces = vec![
        (pallas::Base::from(0b1010u64), 4),
        (pallas::Base::ONE, 1),
        (pallas::Base::from(0b10010u64), 5),
    ];
    let multi_honest = StandaloneMessagePieceCircuit {
        subpieces: multi_subpieces.clone(),
        piece: honest_packed,
        tamper: QAccumulateTamper::Honest,
    };
    MockProver::run(4, &multi_honest, vec![])
        .expect("mock prover")
        .assert_satisfied();

    // Every single-cell tamper on 3-subpiece q_accumulate refused.
    for (label, piece, tamper) in [
        (
            "3-subpiece forged piece = honest + 1",
            honest_packed + pallas::Base::ONE,
            QAccumulateTamper::ForgeFinalAccumulator,
        ),
        (
            "non-zero acc_0",
            honest_packed,
            QAccumulateTamper::NonZeroInitAcc,
        ),
        (
            "tampered intermediate acc_1",
            honest_packed,
            QAccumulateTamper::IntermediateAcc,
        ),
        (
            "tampered subpiece 0",
            honest_packed,
            QAccumulateTamper::TamperSubpiece0,
        ),
    ] {
        let circuit = StandaloneMessagePieceCircuit {
            subpieces: multi_subpieces.clone(),
            piece,
            tamper,
        };
        let err = MockProver::run(4, &circuit, vec![])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("q_accumulate must refuse {label}"));
        println!("CLAIM B standalone refused [{label}]: {err:?}");
    }
}

fn host_sinsemilla_hash_10bits(domain_name: &str, word_10bits: u64) -> pallas::Base {
    let bits: Vec<bool> = (0..10).map(|i| ((word_10bits >> i) & 1) == 1).collect();
    let domain = ::sinsemilla::HashDomain::new(&format!("{domain_name}-M"));
    Option::<pallas::Base>::from(domain.hash(bits.into_iter())).expect("host sinsemilla hash")
}

#[derive(Clone, Debug)]
struct SinsemillaHashProductionCsCircuit {
    honest_subpiece: pallas::Base,
    piece_value: pallas::Base,
    domain: AssetOrchardHashDomain,
    tamper: QAccumulateTamper,
}

impl Circuit<pallas::Base> for SinsemillaHashProductionCsCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            honest_subpiece: pallas::Base::ZERO,
            piece_value: pallas::Base::ZERO,
            domain: self.domain,
            tamper: QAccumulateTamper::Honest,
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

        let piece = MessagePiece::from_field_elem(
            sinsemilla_chip.clone(),
            layouter.namespace(|| "sinsemilla message piece"),
            Value::known(self.piece_value),
            1,
        )?;
        let piece_cell = piece.inner().cell_value();

        assign_message_piece_binding_with_tamper(
            &mut layouter,
            &config.message_piece,
            "production cs sinsemilla message piece",
            &piece_cell,
            self.piece_value,
            &[(subpiece_cell, 10)],
            self.tamper,
        )?;

        let message = Message::from_pieces(sinsemilla_chip.clone(), vec![piece]);
        let domain = HashDomain::new(sinsemilla_chip, ecc_chip, &self.domain);
        let (digest_x, _) = domain.hash(layouter.namespace(|| "sinsemilla hash"), message)?;
        layouter.constrain_instance(digest_x.inner().cell(), config.instance, 1)?;
        Ok(())
    }
}

#[test]
fn claim_b_sinsemilla_note_commit_and_commit_ivk_reject_forged_and_accept_honest() {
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

        // Honest accepted.
        let honest_circuit = SinsemillaHashProductionCsCircuit {
            honest_subpiece: pallas::Base::from(honest_word),
            piece_value: pallas::Base::from(honest_word),
            domain: domain_enum,
            tamper: QAccumulateTamper::Honest,
        };
        MockProver::run(
            11,
            &honest_circuit,
            vec![vec![pallas::Base::from(honest_word), honest_hash]],
        )
        .expect("mock prover")
        .assert_satisfied();
        println!("CLAIM B full Sinsemilla {label} honest: accepted");

        // Forged piece refused.
        let forged_circuit = SinsemillaHashProductionCsCircuit {
            honest_subpiece: pallas::Base::from(honest_word),
            piece_value: pallas::Base::from(forged_word),
            domain: domain_enum,
            tamper: QAccumulateTamper::ForgeFinalAccumulator,
        };
        let err = MockProver::run(
            11,
            &forged_circuit,
            vec![vec![pallas::Base::from(honest_word), forged_hash]],
        )
        .expect("mock prover")
        .verify()
        .expect_err(&format!(
            "Sinsemilla {label} must refuse forged piece under fixed q_accumulate"
        ));
        println!("CLAIM B full Sinsemilla {label} forged refused: {err:?}");
    }

    // Sinsemilla lookup range check still rejects 11-bit piece in 1-word slot.
    let oob_circuit = SinsemillaHashProductionCsCircuit {
        honest_subpiece: pallas::Base::from(1024u64),
        piece_value: pallas::Base::from(1024u64),
        domain: AssetOrchardHashDomain::NoteCommit,
        tamper: QAccumulateTamper::Honest,
    };
    let oob_hash = host_sinsemilla_hash_10bits(ASSET_ORCHARD_NOTE_COMMIT_DOMAIN_V1, 0);
    let oob_err = MockProver::run(
        11,
        &oob_circuit,
        vec![vec![pallas::Base::from(1024u64), oob_hash]],
    )
    .expect("mock prover")
    .verify()
    .expect_err("Sinsemilla lookup table must reject 11-bit piece in 1-word slot");
    println!("CLAIM B Sinsemilla word-range check sanity (1024 refused): {oob_err:?}");
}

// ============================================================================
// Adjacent Gap #1: 255-bit Pallas field < p canonicity & q_pallas_canonical
// ============================================================================

#[derive(Clone, Debug)]
struct PallasCanonicityCircuit {
    target: pallas::Base,
    /// Explicit 255-bit witness vector (little-endian bits).
    bits: [bool; 255],
    tamper_gate_col: Option<usize>,
}

impl PallasCanonicityCircuit {
    fn from_u256_bytes_le(target: pallas::Base, bytes: [u8; 32]) -> Self {
        let mut bits = [false; 255];
        for i in 0..255 {
            bits[i] = ((bytes[i / 8] >> (i % 8)) & 1) == 1;
        }
        Self {
            target,
            bits,
            tamper_gate_col: None,
        }
    }

    fn honest(target: pallas::Base) -> Self {
        Self::from_u256_bytes_le(target, target.to_repr())
    }
}

impl Circuit<pallas::Base> for PallasCanonicityCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            target: pallas::Base::ZERO,
            bits: [false; 255],
            tamper_gate_col: None,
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
            || "canonicity target",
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

        let (msb_cell, acc_126_cell, acc_254_cell) = layouter.assign_region(
            || "255-bit decomposition",
            |mut region| {
                let mut acc_cell = region.assign_advice_from_constant(
                    || "acc_0 = 0",
                    config.advice[1],
                    0,
                    pallas::Base::ZERO,
                )?;
                let mut acc_val = pallas::Base::ZERO;
                let mut msb = None;
                let mut acc_126 = None;
                let mut acc_254 = None;
                for i in 0..255usize {
                    config.q_range.enable(&mut region, i)?;
                    let w = two_pow(i);
                    let b = pallas::Base::from(u64::from(self.bits[i]));
                    region.assign_fixed(|| "weight", config.fixed[0], i, || Value::known(w))?;
                    let b_cell =
                        region.assign_advice(|| "bit", config.advice[0], i, || Value::known(b))?;
                    if i == 254 {
                        msb = Some(b_cell);
                    }
                    acc_val += b * w;
                    acc_cell = region.assign_advice(
                        || "acc_next",
                        config.advice[1],
                        i + 1,
                        || Value::known(acc_val),
                    )?;
                    if i + 1 == 126 {
                        acc_126 = Some(acc_cell.clone());
                    }
                    if i + 1 == 254 {
                        acc_254 = Some(acc_cell.clone());
                    }
                }
                region.constrain_equal(acc_cell.cell(), target_cell.cell())?;
                Ok((
                    msb.expect("msb"),
                    acc_126.expect("acc_126"),
                    acc_254.expect("acc_254"),
                ))
            },
        )?;

        if let Some(tamper_col) = self.tamper_gate_col {
            // Single-cell tamper directly on q_pallas_canonical.
            let shift = pallas_canonicity_shift();
            let a_prime_cell = layouter.assign_region(
                || "tampered q_pallas_canonical",
                |mut region| {
                    config.q_pallas_canonical.enable(&mut region, 0)?;
                    let mut vals = [
                        msb_cell.value().copied(),
                        acc_126_cell.value().copied(),
                        acc_254_cell.value().copied(),
                        msb_cell
                            .value()
                            .copied()
                            .zip(acc_126_cell.value().copied())
                            .map(|(m, low)| m * (low + shift)),
                    ];
                    vals[tamper_col] = vals[tamper_col].map(|v| v + pallas::Base::ONE);
                    let mut out = None;
                    for col in 0..4 {
                        let c = region.assign_advice(
                            || format!("canon_col_{col}"),
                            config.advice[col],
                            0,
                            || vals[col],
                        )?;
                        if col == 3 {
                            out = Some(c);
                        }
                    }
                    Ok(out.expect("a_prime"))
                },
            )?;
            config.range_check.copy_check(
                layouter.namespace(|| "canonicity 130-bit check"),
                a_prime_cell,
                13,
                true,
            )?;
            Ok(())
        } else {
            synthesize_pallas_canonicity_check(
                &mut layouter,
                &config,
                "canonicity test",
                msb_cell,
                acc_126_cell,
                acc_254_cell,
            )
        }
    }
}

fn add_u256_le(a: [u8; 32], b: [u8; 32]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut carry = 0u16;
    for i in 0..32 {
        let sum = u16::from(a[i]) + u16::from(b[i]) + carry;
        out[i] = (sum & 0xff) as u8;
        carry = sum >> 8;
    }
    assert_eq!(carry, 0, "u256 overflow");
    out
}

#[test]
fn pallas_255bit_canonicity_accepts_canonical_and_rejects_non_canonical_and_tampers() {
    // Mathematical identity check: 2^254 + PALLAS_T_P == p == 0 (mod p).
    let two_pow_254 = pallas::Base::from_u128(1u128 << 127).square();
    assert_eq!(
        two_pow_254 + pallas::Base::from_u128(PALLAS_T_P),
        pallas::Base::ZERO
    );

    let p_bytes: [u8; 32] = {
        let mut bytes = [0u8; 32];
        bytes[..16].copy_from_slice(&PALLAS_T_P.to_le_bytes());
        bytes[31] = 0x40; // 2^254
        bytes
    };

    // Canonical boundary values accepted.
    for (label, value) in [
        ("0", pallas::Base::ZERO),
        ("1", pallas::Base::ONE),
        ("7 (odd)", pallas::Base::from(7u64)),
        ("2^254 - 1", two_pow_254 - pallas::Base::ONE),
        ("2^254", two_pow_254),
        ("p - 1 (-1)", -pallas::Base::ONE),
    ] {
        let circuit = PallasCanonicityCircuit::honest(value);
        MockProver::run(11, &circuit, vec![vec![value]])
            .expect("mock prover")
            .assert_satisfied();
        println!("CANONICITY honest [{label}]: accepted");
    }

    // Non-canonical 255-bit decompositions v + p (which equal v mod p with FLIPPED LSB!) refused.
    for (label, v) in [
        ("0 represented as p (LSB flipped 0->1)", pallas::Base::ZERO),
        ("7 represented as 7 + p (LSB flipped 1->0)", pallas::Base::from(7u64)),
        (
            "2^126 represented as 2^126 + p (high bit 126 set with msb=1)",
            pallas::Base::from_u128(1u128 << 126),
        ),
    ] {
        let non_canonical_bytes = add_u256_le(v.to_repr(), p_bytes);
        // Sanity: bit 255 is 0 (fits in 255 bits) and LSB is flipped vs canonical v.
        assert_eq!(non_canonical_bytes[31] & 0x80, 0);
        assert_ne!(non_canonical_bytes[0] & 1, v.to_repr()[0] & 1);
        let circuit = PallasCanonicityCircuit::from_u256_bytes_le(v, non_canonical_bytes);
        let err = MockProver::run(11, &circuit, vec![vec![v]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("non-canonical 255-bit witness must be refused: {label}"));
        println!("CANONICITY non-canonical refused [{label}]: {err:?}");
    }

    // Single-cell tamper of every column of q_pallas_canonical (using v = p - 1 so msb = 1).
    let canon_val = -pallas::Base::ONE;
    for (col, name) in [
        (0usize, "msb"),
        (1, "acc_126"),
        (2, "acc_254"),
        (3, "a_prime"),
    ] {
        let mut circuit = PallasCanonicityCircuit::honest(canon_val);
        circuit.tamper_gate_col = Some(col);
        let err = MockProver::run(11, &circuit, vec![vec![canon_val]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("q_pallas_canonical must refuse tampered {name}"));
        println!("GATE TEST q_pallas_canonical tamper refused [{name}]: {err:?}");
    }
}

// ============================================================================
// Adjacent Gaps #2 & #3: Constant-constrained fee rows and 3-bit note padding
// ============================================================================

#[test]
fn fee_rows_and_note_padding_are_constant_constrained_to_zero() {
    // 1. Swap public_instance[16] (fee_field) must be 0.
    let in0 = leg("a651", 5);
    let in1 = leg("pfUSDC", 9);
    let fields = public_fields();
    let circuit = AssetOrchardSwapConservationCircuit::new(
        [in0, in1],
        [in1, in0],
        true,
        &fields,
    )
    .expect("swap circuit");
    let honest_instance = circuit.public_instance().expect("public instance");
    assert_eq!(honest_instance[16], pallas::Base::ZERO);
    MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![honest_instance.to_vec()],
    )
    .expect("mock prover")
    .assert_satisfied();

    // Tamper fee instance row to 1 (constant constraint on row 16 fails even independently of h_action).
    let mut nonzero_fee_instance = honest_instance;
    nonzero_fee_instance[16] = pallas::Base::ONE;
    let err = MockProver::run(
        ASSET_ORCHARD_CONSERVATION_CORE_K,
        &circuit,
        vec![nonzero_fee_instance.to_vec()],
    )
    .expect("mock prover")
    .verify()
    .expect_err("swap circuit must refuse nonzero public_instance[16] fee");
    println!("CONSTANT CHECK swap fee=1 refused: {err:?}");

    // 2. Private egress public_instance[8] (fee_field) must be 0.
    let mut egress_instance = [pallas::Base::ZERO; ASSET_ORCHARD_PRIVATE_EGRESS_PUBLIC_INSTANCE_LEN];
    egress_instance[0] = pallas::Base::from(1u64);
    egress_instance[5] = pallas::Base::from(2u64);
    egress_instance[7] = pallas::Base::from(10u64);
    egress_instance[8] = pallas::Base::ZERO;
    let h_inputs = private_egress_h_action_poseidon_inputs_from_public_instance(&egress_instance)
        .expect("egress h_action inputs");
    let h_out = crate::asset_orchard::poseidon_hash2(
        "postfiat.asset_orchard.private_egress.h_action.v1",
        &h_inputs[2..],
    )
    .expect("egress h_action hash");
    egress_instance[11] = h_out[0];
    egress_instance[12] = h_out[1];
    let egress_circuit = AssetOrchardPrivateEgressCircuit {
        note: None,
        public_instance: Some(egress_instance),
    };
    MockProver::run(11, &egress_circuit, vec![egress_instance.to_vec()])
        .expect("mock prover")
        .assert_satisfied();

    let mut nonzero_egress_fee = egress_instance;
    nonzero_egress_fee[8] = pallas::Base::ONE;
    let h_inputs_fee =
        private_egress_h_action_poseidon_inputs_from_public_instance(&nonzero_egress_fee)
            .expect("egress h_action inputs");
    let h_out_fee = crate::asset_orchard::poseidon_hash2(
        "postfiat.asset_orchard.private_egress.h_action.v1",
        &h_inputs_fee[2..],
    )
    .expect("egress h_action hash");
    nonzero_egress_fee[11] = h_out_fee[0];
    nonzero_egress_fee[12] = h_out_fee[1];
    let nonzero_egress_circuit = AssetOrchardPrivateEgressCircuit {
        note: None,
        public_instance: Some(nonzero_egress_fee),
    };
    let err = MockProver::run(11, &nonzero_egress_circuit, vec![nonzero_egress_fee.to_vec()])
        .expect("mock prover")
        .verify()
        .expect_err("private egress circuit must refuse nonzero public_instance[8] fee even with valid h_action");
    println!("CONSTANT CHECK private egress fee=1 refused: {err:?}");

    // 3. Note 3-bit zero padding bits are constant-constrained to 0.
    #[derive(Clone, Debug)]
    struct PaddingConstantCircuit {
        tamper_bit: Option<usize>,
    }
    impl Circuit<pallas::Base> for PaddingConstantCircuit {
        type Config = AssetOrchardSwapConservationConfig;
        type FloorPlanner = SimpleFloorPlanner;
        fn without_witnesses(&self) -> Self {
            Self { tamper_bit: None }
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
            let padding = layouter.assign_region(
                || "note zero padding bits",
                |mut region| {
                    (0..3usize)
                        .map(|row| {
                            let val = if self.tamper_bit == Some(row) {
                                pallas::Base::ONE
                            } else {
                                pallas::Base::ZERO
                            };
                            let cell = region.assign_advice(
                                || "zero padding bit",
                                config.advice[6],
                                row,
                                || Value::known(val),
                            )?;
                            region.constrain_constant(cell.cell(), pallas::Base::ZERO)?;
                            Ok(cell)
                        })
                        .collect::<Result<Vec<_>, Error>>()
                },
            )?;
            let packed = synthesize_packed_bit_subpiece(&mut layouter, &config, "padding", &padding)?;
            layouter.constrain_instance(packed.inner().cell(), config.instance, 0)?;
            Ok(())
        }
    }

    MockProver::run(
        11,
        &PaddingConstantCircuit { tamper_bit: None },
        vec![vec![pallas::Base::ZERO]],
    )
    .expect("mock prover")
    .assert_satisfied();
    for bit_idx in 0..3 {
        let err = MockProver::run(
            11,
            &PaddingConstantCircuit {
                tamper_bit: Some(bit_idx),
            },
            vec![vec![two_pow(bit_idx)]],
        )
        .expect("mock prover")
        .verify()
        .expect_err("non-zero padding bit must fail constant constraint");
        println!("CONSTANT CHECK padding bit {bit_idx}=1 refused: {err:?}");
    }
}

// ============================================================================
// Per-gate single-cell dishonest-witness tests for EVERY remaining custom gate:
//   - q_conservation
//   - q_value_nonzero
//   - q_asset_tag_nonzero
//   - q_public_distinct
// ============================================================================

#[derive(Clone, Debug)]
struct QConservationSingleCellCircuit {
    s: pallas::Base,
    in0: pallas::Base,
    in1: pallas::Base,
    out0: pallas::Base,
    out1: pallas::Base,
}

impl Circuit<pallas::Base> for QConservationSingleCellCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            s: pallas::Base::ZERO,
            in0: pallas::Base::ZERO,
            in1: pallas::Base::ZERO,
            out0: pallas::Base::ZERO,
            out1: pallas::Base::ZERO,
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
        layouter.assign_region(
            || "q_conservation single row",
            |mut region| {
                config.q_conservation.enable(&mut region, 0)?;
                region.assign_advice(|| "s", config.advice[0], 0, || Value::known(self.s))?;
                region.assign_advice(|| "in0", config.advice[1], 0, || Value::known(self.in0))?;
                region.assign_advice(|| "in1", config.advice[2], 0, || Value::known(self.in1))?;
                region.assign_advice(|| "out0", config.advice[3], 0, || Value::known(self.out0))?;
                region.assign_advice(|| "out1", config.advice[4], 0, || Value::known(self.out1))?;
                Ok(())
            },
        )
    }
}

#[test]
fn gate_test_q_conservation_refuses_every_single_cell_tamper() {
    let honest = QConservationSingleCellCircuit {
        s: pallas::Base::ONE,
        in0: pallas::Base::from(11u64),
        in1: pallas::Base::from(29u64),
        out0: pallas::Base::from(29u64),
        out1: pallas::Base::from(11u64),
    };
    MockProver::run(11, &honest, vec![vec![]])
        .expect("mock prover")
        .assert_satisfied();

    for (label, mutated) in [
        (
            "s = 2 (non-boolean)",
            QConservationSingleCellCircuit {
                s: pallas::Base::from(2u64),
                ..honest.clone()
            },
        ),
        (
            "s flipped 1 -> 0",
            QConservationSingleCellCircuit {
                s: pallas::Base::ZERO,
                ..honest.clone()
            },
        ),
        (
            "in0 + 1",
            QConservationSingleCellCircuit {
                in0: honest.in0 + pallas::Base::ONE,
                ..honest.clone()
            },
        ),
        (
            "in1 + 1",
            QConservationSingleCellCircuit {
                in1: honest.in1 + pallas::Base::ONE,
                ..honest.clone()
            },
        ),
        (
            "out0 + 1",
            QConservationSingleCellCircuit {
                out0: honest.out0 + pallas::Base::ONE,
                ..honest.clone()
            },
        ),
        (
            "out1 + 1",
            QConservationSingleCellCircuit {
                out1: honest.out1 + pallas::Base::ONE,
                ..honest.clone()
            },
        ),
    ] {
        let err = MockProver::run(11, &mutated, vec![vec![]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("q_conservation must refuse {label}"));
        println!("GATE TEST q_conservation tamper refused [{label}]: {err:?}");
    }
}

#[derive(Clone, Debug)]
struct QValueNonzeroSingleCellCircuit {
    vals: [pallas::Base; 4],
    invs: [pallas::Base; 4],
}

impl Circuit<pallas::Base> for QValueNonzeroSingleCellCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            vals: [pallas::Base::ZERO; 4],
            invs: [pallas::Base::ZERO; 4],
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
        layouter.assign_region(
            || "q_value_nonzero single row",
            |mut region| {
                config.q_value_nonzero.enable(&mut region, 0)?;
                for i in 0..4 {
                    region.assign_advice(
                        || format!("val_{i}"),
                        config.advice[1 + i],
                        0,
                        || Value::known(self.vals[i]),
                    )?;
                    region.assign_advice(
                        || format!("inv_{i}"),
                        config.advice[5 + i],
                        0,
                        || Value::known(self.invs[i]),
                    )?;
                }
                Ok(())
            },
        )
    }
}

#[test]
fn gate_test_q_value_nonzero_refuses_every_single_cell_tamper() {
    let vals = [
        pallas::Base::from(7u64),
        pallas::Base::from(13u64),
        pallas::Base::from(19u64),
        pallas::Base::from(23u64),
    ];
    let invs = vals.map(invert_or_zero);
    let honest = QValueNonzeroSingleCellCircuit { vals, invs };
    MockProver::run(11, &honest, vec![vec![]])
        .expect("mock prover")
        .assert_satisfied();

    for i in 0..4 {
        let mut zero_val = honest.clone();
        zero_val.vals[i] = pallas::Base::ZERO;
        let err = MockProver::run(11, &zero_val, vec![vec![]])
            .expect("mock prover")
            .verify()
            .expect_err("q_value_nonzero must refuse zero value");
        println!("GATE TEST q_value_nonzero tamper refused [val_{i}=0]: {err:?}");

        let mut bad_inv = honest.clone();
        bad_inv.invs[i] += pallas::Base::ONE;
        let err = MockProver::run(11, &bad_inv, vec![vec![]])
            .expect("mock prover")
            .verify()
            .expect_err("q_value_nonzero must refuse tampered inverse");
        println!("GATE TEST q_value_nonzero tamper refused [inv_{i}+1]: {err:?}");
    }
}

#[derive(Clone, Debug)]
struct QAssetTagNonzeroCircuit {
    lo: [pallas::Base; 4],
    hi: [pallas::Base; 4],
    inv_lo: [pallas::Base; 4],
    inv_hi: [pallas::Base; 4],
}

impl Circuit<pallas::Base> for QAssetTagNonzeroCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            lo: [pallas::Base::ZERO; 4],
            hi: [pallas::Base::ZERO; 4],
            inv_lo: [pallas::Base::ZERO; 4],
            inv_hi: [pallas::Base::ZERO; 4],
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
        layouter.assign_region(
            || "q_asset_tag_nonzero",
            |mut region| {
                config.q_asset_tag_nonzero.enable(&mut region, 0)?;
                for i in 0..4 {
                    region.assign_advice(
                        || format!("lo_{i}"),
                        config.advice[1 + i],
                        0,
                        || Value::known(self.lo[i]),
                    )?;
                    region.assign_advice(
                        || format!("hi_{i}"),
                        config.advice[1 + i],
                        1,
                        || Value::known(self.hi[i]),
                    )?;
                    region.assign_advice(
                        || format!("inv_lo_{i}"),
                        config.advice[5 + i],
                        0,
                        || Value::known(self.inv_lo[i]),
                    )?;
                    region.assign_advice(
                        || format!("inv_hi_{i}"),
                        config.advice[5 + i],
                        1,
                        || Value::known(self.inv_hi[i]),
                    )?;
                }
                Ok(())
            },
        )
    }
}

#[test]
fn gate_test_q_asset_tag_nonzero_refuses_zero_tags_and_bad_inverses() {
    let lo = [
        pallas::Base::from(3u64),
        pallas::Base::ZERO,
        pallas::Base::from(5u64),
        pallas::Base::from(7u64),
    ];
    let hi = [
        pallas::Base::ZERO,
        pallas::Base::from(9u64),
        pallas::Base::from(11u64),
        pallas::Base::from(13u64),
    ];
    let honest = QAssetTagNonzeroCircuit {
        lo,
        hi,
        inv_lo: lo.map(invert_or_zero),
        inv_hi: hi.map(invert_or_zero),
    };
    MockProver::run(11, &honest, vec![vec![]])
        .expect("mock prover")
        .assert_satisfied();

    // Every leg with (lo=0, hi=0) must be refused regardless of inv_lo/inv_hi.
    for i in 0..4 {
        let mut zero_tag = honest.clone();
        zero_tag.lo[i] = pallas::Base::ZERO;
        zero_tag.hi[i] = pallas::Base::ZERO;
        zero_tag.inv_lo[i] = pallas::Base::from(42u64);
        zero_tag.inv_hi[i] = pallas::Base::from(99u64);
        let err = MockProver::run(11, &zero_tag, vec![vec![]])
            .expect("mock prover")
            .verify()
            .expect_err("q_asset_tag_nonzero must refuse (0, 0) tag");
        println!("GATE TEST q_asset_tag_nonzero tamper refused [leg_{i}=(0,0)]: {err:?}");
    }

    // Tampering any nonzero limb's inverse by +1 violates lo_nz*(lo_nz - 1) = 0.
    for i in [0usize, 2, 3] {
        let mut bad_inv_lo = honest.clone();
        bad_inv_lo.inv_lo[i] += pallas::Base::ONE;
        let err = MockProver::run(11, &bad_inv_lo, vec![vec![]])
            .expect("mock prover")
            .verify()
            .expect_err("q_asset_tag_nonzero must refuse bad inv_lo");
        println!("GATE TEST q_asset_tag_nonzero tamper refused [inv_lo_{i}+1]: {err:?}");
    }
    for i in [1usize, 2, 3] {
        let mut bad_inv_hi = honest.clone();
        bad_inv_hi.inv_hi[i] += pallas::Base::ONE;
        let err = MockProver::run(11, &bad_inv_hi, vec![vec![]])
            .expect("mock prover")
            .verify()
            .expect_err("q_asset_tag_nonzero must refuse bad inv_hi");
        println!("GATE TEST q_asset_tag_nonzero tamper refused [inv_hi_{i}+1]: {err:?}");
    }
}

#[derive(Clone, Debug)]
struct QPublicDistinctCircuit {
    left: pallas::Base,
    right: pallas::Base,
    inverse: pallas::Base,
}

impl Circuit<pallas::Base> for QPublicDistinctCircuit {
    type Config = AssetOrchardSwapConservationConfig;
    type FloorPlanner = SimpleFloorPlanner;

    fn without_witnesses(&self) -> Self {
        Self {
            left: pallas::Base::ZERO,
            right: pallas::Base::ZERO,
            inverse: pallas::Base::ZERO,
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
        layouter.assign_region(
            || "q_public_distinct",
            |mut region| {
                config.q_public_distinct.enable(&mut region, 0)?;
                region.assign_advice(|| "left", config.advice[0], 0, || Value::known(self.left))?;
                region.assign_advice(|| "right", config.advice[0], 1, || Value::known(self.right))?;
                region.assign_advice(
                    || "inverse",
                    config.advice[1],
                    0,
                    || Value::known(self.inverse),
                )?;
                Ok(())
            },
        )
    }
}

#[test]
fn gate_test_q_public_distinct_refuses_equal_values_and_single_cell_tampers() {
    let left = pallas::Base::from(100u64);
    let right = pallas::Base::from(200u64);
    let honest = QPublicDistinctCircuit {
        left,
        right,
        inverse: invert_or_zero(left - right),
    };
    MockProver::run(11, &honest, vec![vec![]])
        .expect("mock prover")
        .assert_satisfied();

    for (label, mutated) in [
        (
            "left == right (inverse=0)",
            QPublicDistinctCircuit {
                left,
                right: left,
                inverse: pallas::Base::ZERO,
            },
        ),
        (
            "left == right (arbitrary inverse=7)",
            QPublicDistinctCircuit {
                left,
                right: left,
                inverse: pallas::Base::from(7u64),
            },
        ),
        (
            "left + 1",
            QPublicDistinctCircuit {
                left: left + pallas::Base::ONE,
                ..honest.clone()
            },
        ),
        (
            "right + 1",
            QPublicDistinctCircuit {
                right: right + pallas::Base::ONE,
                ..honest.clone()
            },
        ),
        (
            "inverse + 1",
            QPublicDistinctCircuit {
                inverse: honest.inverse + pallas::Base::ONE,
                ..honest.clone()
            },
        ),
    ] {
        let err = MockProver::run(11, &mutated, vec![vec![]])
            .expect("mock prover")
            .verify()
            .expect_err(&format!("q_public_distinct must refuse {label}"));
        println!("GATE TEST q_public_distinct tamper refused [{label}]: {err:?}");
    }
}
