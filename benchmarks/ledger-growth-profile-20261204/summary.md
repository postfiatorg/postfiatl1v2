Rows: 2259 blocks, heights 1..2259; ledger 0.00 MB at 1, 47.26 MB at 2259.

### Components: fits and medians (all rows; ms)

| component | ms per ledger MB | intercept ms | R² | ms per block | intercept ms | R² | median 100-150 | median last 50 | last/early |
|---|---|---|---|---|---|---|---|---|---|
| execute | -3.550 | 177.76 | 0.02 | -0.0784 | 235.47 | 0.02 | 2.36 | 14.00 | 5.9x |
| state_root | 4.204 | 3.25 | 0.97 | 0.0634 | -31.76 | 0.48 | 3.10 | 194.96 | 62.8x |
| loop | 0.668 | 181.04 | 0.00 | -0.0149 | 203.68 | 0.00 | 5.89 | 210.46 | 35.7x |
| ledger decode | 0.432 | 2.43 | 0.82 | 0.0070 | -1.77 | 0.47 | 0.80 | 21.78 | 27.2x |
| 4 records decode | 0.470 | 3.75 | 0.78 | 0.0083 | -1.49 | 0.52 | 1.22 | 24.42 | 20.0x |
| ledger encode | 1.118 | -0.18 | 0.97 | 0.0150 | -7.40 | 0.38 | 1.28 | 51.55 | 40.1x |
| 4 records encode | 1.170 | 1.60 | 0.97 | 0.0168 | -7.19 | 0.43 | 1.72 | 55.30 | 32.2x |
| ledger redb_write | 5.983 | -0.65 | 0.99 | 0.0798 | -38.77 | 0.38 | 8.77 | 277.21 | 31.6x |
| 4 records redb_write | 6.205 | 14.14 | 0.98 | 0.0887 | -32.03 | 0.44 | 15.18 | 301.85 | 19.9x |
| ledger file_write | 0.648 | 4.45 | 0.80 | 0.0081 | 0.96 | 0.27 | 3.96 | 34.76 | 8.8x |
| 4 records file_write | 0.625 | 16.08 | 0.51 | 0.0070 | 13.63 | 0.14 | 12.98 | 44.42 | 3.4x |

### Medians by 250-block range (ms; ledger MB is the range median)

| heights | ledger MB | execute | state_root | ledger decode | ledger encode | ledger redb_write | ledger file_write | 4 records redb_write | loop |
|---|---|---|---|---|---|---|---|---|---|
| 1-250 | 1.5 | 2.6 | 3.3 | 0.9 | 1.5 | 9.5 | 5.8 | 16.3 | 6.1 |
| 251-500 | 2.7 | 5.7 | 6.0 | 2.1 | 2.3 | 14.7 | 4.9 | 23.1 | 13.5 |
| 501-750 | 2.9 | 7.1 | 8.8 | 2.7 | 2.7 | 16.1 | 5.0 | 25.9 | 17.2 |
| 751-1000 | 3.2 | 8.8 | 12.0 | 3.3 | 3.2 | 17.7 | 6.5 | 33.2 | 23.1 |
| 1001-1250 | 3.7 | 1.5 | 22.7 | 4.3 | 3.7 | 19.2 | 5.9 | 38.4 | 25.5 |
| 1251-1500 | 3.9 | 8.7 | 23.4 | 4.5 | 3.7 | 19.5 | 5.3 | 37.9 | 31.6 |
| 1501-1750 | 4.2 | 340.3 | 25.4 | 5.1 | 4.1 | 20.7 | 5.6 | 40.1 | 366.2 |
| 1751-2000 | 4.4 | 1.2 | 29.3 | 5.6 | 4.6 | 23.7 | 6.5 | 47.2 | 37.1 |
| 2001-2250 | 47.2 | 13.8 | 194.0 | 21.5 | 50.5 | 275.0 | 34.5 | 298.7 | 209.4 |
| 2251-2259 | 47.3 | 22.7 | 196.6 | 21.8 | 50.3 | 277.0 | 30.7 | 300.3 | 228.3 |

Fits on the 1330 rows with the v2 state root (ordered history active), against ledger MB:

| component | ms per ledger MB | intercept ms | R² |
|---|---|---|---|
| execute | -2.246 | 121.99 | 0.04 |
| state_root | 4.060 | 9.03 | 0.97 |
| loop | 1.827 | 131.03 | 0.03 |
| ledger decode | 0.405 | 3.48 | 0.82 |
| 4 records decode | 0.425 | 5.49 | 0.78 |
| ledger encode | 1.121 | -0.33 | 0.97 |
| 4 records encode | 1.149 | 2.45 | 0.97 |
| ledger redb_write | 6.020 | -2.13 | 0.99 |
| 4 records redb_write | 6.096 | 18.46 | 0.98 |
| ledger file_write | 0.662 | 3.89 | 0.86 |
| 4 records file_write | 0.649 | 15.15 | 0.68 |

### Records at the tip (one row, height 2259)

| record | bytes | encode ms | decode ms | redb write ms | file write ms |
|---|---|---|---|---|---|
| ledger | 47,262,406 | 50.146 | 21.648 | 293.683 | 35.826 |
| governance | 3,684,132 | 3.258 | 2.127 | 17.040 | 9.215 |
| shielded | 514,601 | 0.346 | 0.517 | 3.751 | 2.736 |
| bridge | 47 | 0.002 | 0.003 | 1.205 | 1.720 |

### Sum decode + state root + encode + redb write

- four records: measured, median of the last 50 blocks: 580 ms; fit at the tip (47.3 MB): 592 ms; arithmetic from the fit, not runs: 5.7 s at 10x (473 MB), 57.0 s at 100x (4726 MB)
- ledger only, plus state root: measured, median of the last 50 blocks: 551 ms; fit at the tip (47.3 MB): 560 ms; arithmetic from the fit, not runs: 5.6 s at 10x (473 MB), 55.5 s at 100x (4726 MB)

### Ledger fields that grow (fields.tsv, samples 25..2259; field bytes plus JSON framing equal the ledger record at 91 of 91 samples)

| field | bytes @500 | bytes @1000 | bytes @1500 | bytes @2000 | bytes @2259 | count @500 | count @1000 | count @1500 | count @2000 | count @2259 | bytes/block 1750->2259 | share @2259 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| fastpay_version_fences | 1,990,946 | 1,990,946 | 2,189,038 | 28,570,986 | 41,502,134 | 39 | 39 | 43 | 536 | 777 | 77,236 | 87.8% |
| owned_objects | 278,498 | 278,498 | 298,696 | 2,515,714 | 3,650,441 | 69 | 69 | 74 | 623 | 904 | 6,585 | 7.7% |
| vault_bridge_receipts | 62,413 | 151,940 | 215,214 | 383,098 | 383,098 | 30 | 73 | 104 | 187 | 187 | 40 | 0.8% |
| accounts | 52,803 | 90,688 | 164,184 | 225,112 | 233,561 | 19 | 45 | 75 | 97 | 103 | 127 | 0.5% |
| pftl_uniswap_receipts | 48,901 | 144,910 | 203,639 | 205,667 | 207,188 | 78 | 232 | 328 | 332 | 335 | 7 | 0.4% |
| nav_reserve_packets | 35,804 | 89,764 | 152,428 | 172,914 | 188,274 | 17 | 26 | 40 | 44 | 47 | 70 | 0.4% |
| vault_bridge_deposits | 50,454 | 124,873 | 145,581 | 150,758 | 150,758 | 30 | 73 | 85 | 88 | 88 | 3 | 0.3% |
| vault_bridge_allocations | 23,115 | 53,498 | 74,965 | 132,582 | 132,582 | 33 | 76 | 107 | 190 | 190 | 14 | 0.3% |
| vault_bridge_redemptions | 52,168 | 89,992 | 104,274 | 119,782 | 119,782 | 25 | 43 | 50 | 57 | 57 | 30 | 0.3% |
| nfts | 0 | 0 | 0 | 0 | 99,205 | 0 | 0 | 0 | 0 | 201 | 195 | 0.2% |
| fastswap_committees | 42,675 | 42,675 | 85,337 | 85,337 | 85,337 | 1 | 1 | 2 | 2 | 2 | 0 | 0.2% |
| pftl_uniswap_routes | 35,042 | 64,439 | 84,362 | 84,366 | 84,366 | 2 | 2 | 5 | 5 | 5 | 0 | 0.2% |
| fast_lane_checkpoint_anchors | 0 | 0 | 70,950 | 70,950 | 70,950 | 0 | 0 | 1 | 1 | 1 | 0 | 0.2% |
| additional_solana_routes | 0 | 0 | 10,647 | 57,959 | 57,959 | 0 | 0 | 5 | 20 | 20 | 20 | 0.1% |
| fastpay_recovery_committees | 24,333 | 24,333 | 48,668 | 48,668 | 48,668 | 1 | 1 | 2 | 2 | 2 | 0 | 0.1% |
| trustlines | 7,902 | 20,033 | 35,489 | 45,493 | 45,493 | 19 | 48 | 85 | 109 | 109 | 7 | 0.1% |
| fast_lane_deposit_receipts | 38,833 | 38,833 | 38,833 | 38,833 | 38,833 | 5 | 5 | 5 | 5 | 5 | 0 | 0.1% |
| vault_bridge_bucket_states | 2,280 | 5,275 | 11,827 | 22,755 | 22,755 | 3 | 7 | 15 | 28 | 28 | 7 | 0.0% |
| nav_proof_profiles | 7,870 | 14,648 | 22,633 | 22,633 | 22,633 | 10 | 18 | 27 | 27 | 27 | 0 | 0.0% |
| asset_definitions | 2,091 | 4,915 | 11,939 | 21,078 | 21,078 | 6 | 11 | 23 | 36 | 36 | 6 | 0.0% |
| fx_fix_reservations | 0 | 19,537 | 19,537 | 19,537 | 19,537 | 0 | 24 | 24 | 24 | 24 | 0 | 0.0% |
| fast_lane_asset_rules | 15,097 | 15,097 | 15,097 | 15,097 | 15,097 | 2 | 2 | 2 | 2 | 2 | 0 | 0.0% |
| fast_ingress_campaigns | 13,160 | 13,160 | 13,160 | 13,160 | 13,160 | 1 | 1 | 1 | 1 | 1 | 0 | 0.0% |
| ethereum_arbitrum_finality_states | 12,990 | 12,990 | 12,990 | 12,990 | 12,990 | 1 | 1 | 1 | 1 | 1 | 0 | 0.0% |
| nav_assets | 3,474 | 4,687 | 7,598 | 7,600 | 7,600 | 5 | 7 | 11 | 11 | 11 | 0 | 0.0% |
| offers | 0 | 0 | 6,820 | 6,820 | 6,820 | 0 | 0 | 11 | 11 | 11 | 0 | 0.0% |
| fx_fix_states | 0 | 5,840 | 5,840 | 5,840 | 5,840 | 0 | 5 | 5 | 5 | 5 | 0 | 0.0% |
| market_ops_envelopes | 3,413 | 3,413 | 3,413 | 3,413 | 3,413 | 1 | 1 | 1 | 1 | 1 | 0 | 0.0% |
| nav_redemptions | 3,398 | 3,398 | 3,398 | 3,398 | 3,398 | 5 | 5 | 5 | 5 | 5 | 0 | 0.0% |
| solana_route | 0 | 0 | 2,116 | 2,116 | 2,116 | 0 | 0 | 2 | 2 | 2 | 0 | 0.0% |
| fastswap_policy_snapshots | 1,807 | 1,807 | 1,807 | 1,807 | 1,807 | 1 | 1 | 1 | 1 | 1 | 0 | 0.0% |
| market_ops_policies | 839 | 839 | 839 | 839 | 839 | 1 | 1 | 1 | 1 | 1 | 0 | 0.0% |
| arc_finality_states | 0 | 818 | 818 | 818 | 818 | 0 | 1 | 1 | 1 | 1 | 0 | 0.0% |
| pftl_uniswap_source_custody | 0 | 0 | 685 | 685 | 685 | 0 | 0 | 3 | 3 | 3 | 0 | 0.0% |
| beacon_finality_states | 0 | 0 | 631 | 631 | 631 | 0 | 0 | 1 | 1 | 1 | 0 | 0.0% |
| redeemed_fast_lane_exit_claims | 516 | 516 | 516 | 516 | 516 | 3 | 3 | 3 | 3 | 3 | 0 | 0.0% |
| fast_lane_reserves | 468 | 468 | 468 | 468 | 468 | 2 | 2 | 2 | 2 | 2 | 0 | 0.0% |
| nav_attestors | 138 | 407 | 407 | 407 | 407 | 1 | 3 | 3 | 3 | 3 | 0 | 0.0% |
| fast_lane_prepare_fences | 0 | 0 | 72 | 72 | 72 | 0 | 0 | 1 | 1 | 1 | 0 | 0.0% |
| fastswap_activation_height | 3 | 3 | 3 | 3 | 3 | 1 | 1 | 1 | 1 | 1 | 0 | 0.0% |

### Whole-ledger operations at the tip (tip.tsv; ms over the repeats)

| operation | repeats | median | min | max | note |
|---|---|---|---|---|---|
| `read_fastpay_ledger` | 5 | 272.560 | 270.658 | 285.624 | lease, tip, redb get + HMAC check + decode, speculative journal |
| `NodeStore::read_ledger` | 5 | 280.338 | 274.444 | 297.264 | redb get + HMAC check + decode |
| `fastpay_pre_state_effects_for_next_block` | 5 | 188.503 | 176.602 | 197.980 | one call: 777 anchor reads (Consensusless + Confirmed) of 777 fences; 0 unanchored |
| `validate_state_file_value_size` | 5 | 21.811 | 19.921 | 22.686 | ledger, pretty JSON into a byte counter; fits: true |
| `write_fastpay_ledger_snapshot_sidecar` | 5 | 90.651 | 76.696 | 103.780 | the commit path's function, into the profile folder |
| `replicated_state_root_of_parts` | 5 | 206.021 | 199.118 | 221.256 | tip state; FastPay recovery commitment V2 (V2 hashes each fence's full certificate) |

### This run against blocks-run1.tsv (medians, ms; change = this / other - 1)

| component | other 100-150 | this 100-150 | change | other last 50 | this last 50 | change |
|---|---|---|---|---|---|---|
| execute | 2.30 | 2.36 | +2.6% | 14.67 | 14.00 | -4.6% |
| state_root | 2.80 | 3.10 | +10.9% | 199.35 | 194.96 | -2.2% |
| loop | 5.44 | 5.89 | +8.2% | 214.60 | 210.46 | -1.9% |
| ledger decode | 0.74 | 0.80 | +7.9% | 22.22 | 21.78 | -2.0% |
| 4 records decode | 1.17 | 1.22 | +4.7% | 25.19 | 24.42 | -3.0% |
| ledger encode | 1.20 | 1.28 | +7.1% | 51.39 | 51.55 | +0.3% |
| 4 records encode | 1.79 | 1.72 | -4.3% | 55.25 | 55.30 | +0.1% |
| ledger redb_write | 8.28 | 8.77 | +6.0% | 279.47 | 277.21 | -0.8% |
| 4 records redb_write | 14.12 | 15.18 | +7.5% | 305.02 | 301.85 | -1.0% |
| ledger file_write | 3.85 | 3.96 | +2.8% | 34.88 | 34.76 | -0.3% |
| 4 records file_write | 11.24 | 12.98 | +15.5% | 44.40 | 44.42 | +0.0% |

### Baseline (no profile) against the profiled replay

- baseline verify-blocks wall: 434.6 s; profiled wall: 715.1 s, of which the profile's own steps 252.2 s, leaving 462.9 s
- profiled sums over 2259 blocks: execute 331.7 s, state root 90.0 s, execute + state root 421.8 s, whole loop body 422.1 s
- baseline wall minus the profiled loop body (store reads and checks outside the loop): 12.5 s
- reports identical: True
