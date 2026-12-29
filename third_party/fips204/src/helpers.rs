use crate::types::{R, T, T0};
use crate::{Q, ZETA};

// Some arith routines leverage dilithium https://github.com/PQClean/PQClean/tree/master/crypto_sign

// # Algorithm 43 `BitRev8()` is not implemented; zetas are pulled from pre-computed table
// `ZETA_TABLE_MONT`; see below (near end)

/// # Macro ensure!()
/// If the condition is not met, return an error Result. Borrowed from the `anyhow` crate.
macro_rules! ensure {
    ($cond:expr, $msg:literal $(,)?) => {
        if !$cond {
            return Err($msg);
        }
    };
}

pub(crate) use ensure; // make available throughout crate

/// Ensure all coefficients of polynomial `w` are within -lo to +hi (inclusive)
/// Note, while both range parameters are i32, they should be both non-negative
pub(crate) fn is_in_range(w: &R, lo: i32, hi: i32) -> bool {
    w.0.iter().all(|&e| (e >= -lo) && (e <= hi)) // success is CT, failure vartime
}

/// Partial Barrett-style reduction
// Arguably very slightly faster than single-step i128 below; worth more experimentation
#[allow(dead_code, clippy::cast_possible_truncation)]
pub(crate) const fn partial_reduce64(a: i64) -> i32 {
    const M: i64 = (1 << 48) / (Q as i64);
    debug_assert!(a.abs() < (67_058_539 << 32), "partial_reduce64 input");
    let x = a >> 23;
    let a = a - x * (Q as i64);
    let x = a >> 23;
    let a = a - x * (Q as i64);
    let q = (a * M) >> 48;
    let res = a - q * (Q as i64);
    debug_assert!(res.abs() < 2 * Q as i64, "partial_reduce64 output");
    res as i32
}

#[allow(dead_code, clippy::cast_possible_truncation)] // I may come back to this and experiment more
pub(crate) const fn partial_reduce64b(a: i64) -> i32 {
    const MM: i64 = ((1 << 64) / (Q as i128)) as i64;
    let q = (a as i128 * MM as i128) >> 64; // only top half is relevant
    let res = a - (q as i64 * Q as i64);
    debug_assert!(res.abs() < 2 * Q as i64, "partial_reduce64b output");
    res as i32
}

/// Partially reduce a signed 32-bit value mod Q ---> `-Q <~ result <~ Q`
// Considering the positive case for `a`, bits 23 and above can be loosely
// viewed as the 'number of Q' contained within `a` (with some rounding-down
// error). So, increment these bits and then subtract off the corresponding
// number of Q. The result is within (better than) -Q < res < Q.
pub(crate) const fn partial_reduce32(a: i32) -> i32 {
    debug_assert!(a.abs() < 2_143_289_344, "partial_reduce32 input");
    let x = a.wrapping_add(1 << 22) >> 23;
    let res = a.wrapping_sub(x.wrapping_mul(Q));
    debug_assert!(res.abs() < Q, "partial_reduce32 output");
    res
}

// Upstream fips204 0.5.2
#[inline]
pub(crate) fn neg_mask(x: i32) -> i32 {
    core::hint::black_box(core::hint::black_box(x) >> 31)
}

pub(crate) fn full_reduce32(a: i32) -> i32 {
    debug_assert!(a.abs() < 2_143_289_344, "full_reduce32 input");
    let x = partial_reduce32(a); // puts us within better than -Q to +Q
    let res = x.wrapping_add(neg_mask(x) & Q); // add Q if negative
    debug_assert!(res < Q, "full_reduce32 output");
    res
}

// Note: this is only used on 'fixed' security parameters (not secret values), so as not to impact CT
/// Bit length required to express `a` in bits
pub(crate) const fn bit_length(x: i32) -> usize {
    x.ilog2() as usize + 1
}

/// Mod +/- see definition on page 6.
/// If `α` is a positive integer and `m ∈ Z` or `m ∈ Z_α` , then m mod± α denotes the unique
/// element `m′ ∈ Z` in the range `−α/2 < m′ ≤ α/2` such that `m` and `m′` are congruent
/// modulo `α`.  'ready to optimize'
pub(crate) fn center_mod(m: i32) -> i32 {
    debug_assert!(m.abs() < 2_143_289_344, "center_mod input"); // for clarity; caught in full_reduce32
    let t = full_reduce32(m);
    let over2 = (Q / 2).wrapping_sub(t); // check if t is larger than Q/2
    let res = t.wrapping_sub(neg_mask(over2) & Q); // sub Q if over2 is negative
    debug_assert_eq!(m.rem_euclid(Q), res.rem_euclid(Q), "center_mod output");
    res
}

/// Matrix by vector multiplication; e.g., fips 203 top of page 10, first row: `w_hat` = `A_hat` mul `u_hat`
#[must_use]
pub(crate) fn mat_vec_mul<const K: usize, const L: usize>(
    a_hat: &[[T; L]; K], u_hat: &[T; L],
) -> [T; K] {
    crate::cycle_tracking::write(b"cycle-tracker-report-start:mldsa.pointwise.matvec\n");
    let mut w_hat = [T0; K];
    let u_hat_mont = to_mont(u_hat);
    for i in 0..K {
        #[cfg(feature = "riscv32-verify-arithmetic")]
        for n in 0..256 {
            // Montgomery reduction is linear modulo q. Accumulating the bounded
            // K-by-L dot product in i64 and reducing once removes L-1 reductions
            // and L-1 output load/stores per coefficient. ML-DSA's largest
            // parameter set has L=7, so the sum remains far inside Algorithm
            // 49's signed input bound.
            let mut dot_product = 0i64;
            #[allow(clippy::needless_range_loop)] // fixed-size protocol parameter
            for j in 0..L {
                dot_product += i64::from(a_hat[i][j].0[n]) * i64::from(u_hat_mont[j].0[n]);
            }
            w_hat[i].0[n] = mont_reduce(dot_product);
        }
        #[cfg(not(feature = "riscv32-verify-arithmetic"))]
        #[allow(clippy::needless_range_loop)] // match the pinned upstream implementation
        for j in 0..L {
            w_hat[i].0.iter_mut().enumerate().for_each(|(n, e)| {
                *e += mont_reduce(i64::from(a_hat[i][j].0[n]) * i64::from(u_hat_mont[j].0[n]));
            });
        }
    }
    crate::cycle_tracking::write(b"cycle-tracker-report-end:mldsa.pointwise.matvec\n");
    w_hat
}

// Note Algorithm 44 has been dissolved into its place of use(s)

/// # Algorithm 46: `AddVectorNTT(v_hat, w_hat)` on page 45.
/// Computes the sum `v_hat + w_hat` of two vectors `v_hat`, `w_hat` over `𝑇_𝑞`.
///
/// **Input**:  `ℓ ∈ ℕ, v_hat ∈ 𝑇_𝑞^ℓ , w_hat ∈ 𝑇_𝑞^ℓ`. <br>
/// **Output**: `u_hat ∈ 𝑇_𝑞^ℓ`.
#[must_use]
pub(crate) fn add_vector_ntt<const K: usize>(v_hat: &[R; K], w_hat: &[R; K]) -> [R; K] {
    core::array::from_fn(|k| R(core::array::from_fn(|n| v_hat[k].0[n] + w_hat[k].0[n])))
}

#[allow(clippy::cast_possible_truncation)] // as i32
pub(crate) fn to_mont<const L: usize>(vec_a: &[T; L]) -> [T; L] {
    #[cfg(feature = "riscv32-verify-arithmetic")]
    {
        // R^2 mod q for R=2^32. One Montgomery reduction computes
        // x*R^2*R^-1 = x*R (mod q), replacing the multi-step 64-bit Barrett
        // reduction previously used for x<<32. This is materially cheaper on
        // SP1's 32-bit RISC-V target.
        const R2_MOD_Q: i64 = 2_365_951;
        core::array::from_fn(|l| {
            T(core::array::from_fn(|n| mont_reduce(i64::from(vec_a[l].0[n]) * R2_MOD_Q)))
        })
    }
    #[cfg(not(feature = "riscv32-verify-arithmetic"))]
    {
        core::array::from_fn(|l| {
            T(core::array::from_fn(|n| partial_reduce64(i64::from(vec_a[l].0[n]) << 32)))
        })
    }
}

pub(crate) fn infinity_norm<const ROW: usize>(w: &[R; ROW]) -> i32 {
    let mut max = 0i32;
    for row in w {
        for &element in &row.0 {
            // `centered` is within [−Q/2, Q/2], and `abs` and `max` are within [0, Q/2], so
            // neither subtraction can wrap
            let centered = center_mod(element);
            let sign = neg_mask(centered); // all ones if negative
            let abs = (centered ^ sign).wrapping_sub(sign);
            let max_is_less = neg_mask(max.wrapping_sub(abs)); // all ones if max < abs
            max ^= (max ^ abs) & max_is_less;
        }
    }
    max
}

/// # Algorithm 49: MontgomeryReduce(𝑎) on page 50.
/// Computes 𝑎 ⋅ 2−32 mod 𝑞.
///
/// **Input**:  Integer 𝑎 with −2^{31}*𝑞 ≤ 𝑎 ≤ 2^{31}*𝑞.
/// **Output**: 𝑟 ≡ 𝑎 ⋅ 2^{−32} mod 𝑞.
#[allow(clippy::cast_possible_truncation)] // a as i32, res as i32
pub(crate) const fn mont_reduce(a: i64) -> i32 {
    const QINV: i32 = 58_728_449; // (Q * QINV) % 2**32 = 1
    debug_assert!(a >= -17_996_808_479_301_632, "mont_reduce input (a)");
    debug_assert!(a <= 17_996_808_470_921_215, "mont_reduce input (b)");
    let t = (a as i32).wrapping_mul(QINV);
    let res = (a - (t as i64).wrapping_mul(Q as i64)) >> 32;
    debug_assert!(res < (Q as i64), "mont_reduce output 1");
    debug_assert!(-(Q as i64) < res, "mont_reduce output 2");
    res as i32
}

// ----- The following function only runs at compile time (thus, not CT etc) -----

#[allow(clippy::cast_possible_truncation)]
const fn gen_zeta_table_mont() -> [i32; 256] {
    let mut result = [0i32; 256];
    let mut x = 1i64;
    let mut i = 0u32;
    while i < 256 {
        result[(i as u8).reverse_bits() as usize] = ((x << 32) % (Q as i64)) as i32;
        x = (x * ZETA as i64) % (Q as i64);
        i += 1;
    }
    result
}

pub(crate) static ZETA_TABLE_MONT: [i32; 256] = gen_zeta_table_mont();

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "riscv32-verify-arithmetic")]
    fn to_mont_reference<const L: usize>(values: &[T; L]) -> [T; L] {
        core::array::from_fn(|l| {
            T(core::array::from_fn(|n| partial_reduce64(i64::from(values[l].0[n]) << 32)))
        })
    }

    #[test]
    fn check_zeta() {
        let val = gen_zeta_table_mont();
        assert_eq!(val[0], 4_193_792);
        assert_eq!(val[1], 25_847);
        assert_eq!(val[2], 5_771_523);
    }

    #[test]
    fn test_partial_reduce64b() {
        // Test with various input values
        assert_eq!(partial_reduce64b(0), 0);
        assert_eq!(partial_reduce64b(i64::from(Q)), partial_reduce64(i64::from(Q)));
        assert_eq!(partial_reduce64b(i64::from(-Q)), partial_reduce64b(i64::from(-Q)));

        // Test with large positive and negative values
        let large_pos = i64::MAX / 64;
        let large_neg = -i64::MAX / 64;
        assert!(partial_reduce64b(large_pos).abs() < 2 * Q);
        assert!(partial_reduce64b(large_neg).abs() < 2 * Q);

        // Test with some specific values
        assert_eq!(partial_reduce64b(12_345_678), partial_reduce64(12_345_678));
        assert_eq!(partial_reduce64b(-12_345_678), partial_reduce64(-12_345_678));
    }

    #[cfg(feature = "riscv32-verify-arithmetic")]
    #[test]
    fn optimized_to_mont_is_reference_equivalent_mod_q() {
        let inputs = [T(core::array::from_fn(|index| {
            let magnitude = i32::try_from(index).unwrap() * 131_071;
            if index % 2 == 0 {
                magnitude
            } else {
                -magnitude
            }
        }))];
        let optimized = to_mont(&inputs);
        let reference = to_mont_reference(&inputs);
        for (actual, expected) in optimized[0].0.iter().zip(reference[0].0.iter()) {
            assert_eq!(actual.rem_euclid(Q), expected.rem_euclid(Q));
        }
    }

    #[cfg(feature = "riscv32-verify-arithmetic")]
    #[test]
    fn accumulated_pointwise_reduction_is_reference_equivalent_mod_q() {
        const K: usize = 6;
        const L: usize = 5;
        const Q_USIZE: usize = 8_380_417;
        let matrix: [[T; L]; K] = core::array::from_fn(|row| {
            core::array::from_fn(|column| {
                T(core::array::from_fn(|coefficient| {
                    i32::try_from((row * 977 + column * 313 + coefficient * 17) % Q_USIZE).unwrap()
                }))
            })
        });
        let vector: [T; L] = core::array::from_fn(|column| {
            T(core::array::from_fn(|coefficient| {
                i32::try_from((column * 733 + coefficient * 29) % Q_USIZE).unwrap()
            }))
        });
        let optimized = mat_vec_mul(&matrix, &vector);
        let vector_mont = to_mont_reference(&vector);
        for row in 0..K {
            for coefficient in 0..256 {
                let mut reference = 0i32;
                for column in 0..L {
                    reference += mont_reduce(
                        i64::from(matrix[row][column].0[coefficient])
                            * i64::from(vector_mont[column].0[coefficient]),
                    );
                }
                assert_eq!(optimized[row].0[coefficient].rem_euclid(Q), reference.rem_euclid(Q));
            }
        }
    }
}
