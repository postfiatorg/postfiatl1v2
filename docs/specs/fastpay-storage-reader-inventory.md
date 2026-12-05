# FastPay storage reader inventory

Locations in the [source tree](https://github.com/postfiatorg/postfiatl1v2/tree/cd480946c5ea48a96d1ca20aafbcfe77341dc210) support the [reader migration table](fastpay-storage-performance-v1.md#reader-inventory). Each number is a matching line. Ranges are inclusive. The search covers every tracked text file in the pinned tree, including clients, tools, tests, fixtures and documentation. It also includes writes and type definitions. Compiled artifacts have no source line numbers.

| Search | Matching lines | Files |
|---|---:|---:|
| Fences and block effects | 698 | 97 |
| Reveals | 114 | 27 |
| Anchors and order lookups | 203 | 16 |
| Certificates and accessors | 762 | 127 |
| Additional reader and writer entry points | 364 | 66 |
| Checkpoint and snapshot accessors | 95 | 26 |
| Unqualified certificate field | 6,418 | 828 |
| Distinct file/line pairs | 8,386 | 895 |

### FastPay symbols and their callers

These 218 files contain a named symbol from the named searches above. Their 4,364 lines include the bare word `certificate` in the same files. This includes multiline accesses such as `.certificate` on its own line, field initializers, serialized field names and destructuring. Some matches in these files belong to other certificate types. Signed block effects use the historical witness, local pending effects use the journal, and certified-state readers use the same-tip keyed join.

| Path | Matching lines |
|---|---|
| `benchmarks/storage-scaling/run_campaign.py` | 56, 2007, 2010, 2013, 2368, 2403, 2419 |
| `big_milestone/changelog/02-message-protocol.md` | 50, 55 |
| `big_milestone/feedback/round-1/02-message-protocol.md` | 162, 168–169, 189, 192, 282, 409, 416 |
| `big_milestone/feedback/round-1/raw/02-message-protocol--gemini-4-neon.json` | 4 |
| `big_milestone/feedback/round-2/02-message-protocol.md` | 25, 29, 55, 83, 86, 88–89, 120, 162, 209, 260, 351 |
| `big_milestone/feedback/round-2/raw/02-message-protocol--gemini-4-neon.json` | 4 |
| `big_milestone/feedback/round-3/02-message-protocol.md` | 48, 83, 89, 98, 100, 153, 233 |
| `big_milestone/feedback/round-3/raw/02-message-protocol--gemini-4-neon.json` | 4 |
| `big_milestone/feedback/round-4/02-message-protocol.md` | 31, 33–34, 60, 67 |
| `big_milestone/feedback/round-4/raw/02-message-protocol--gemini-4-neon.json` | 4 |
| `big_milestone/pillars/02-message-protocol.md` | 50, 76, 104 |
| `crates/execution/src/fastlane_primary.rs` | 32, 35, 228–229, 250, 267, 270, 283, 286–287, 292, 306, 308, 313, 315, 323, 328, 333, 338, 350, 364, 371, 382, 386, 394, 418–419, 425, 511, 532, 834, 837–839, 851, 855–856, 861, 866–867, 870–871, 877, 881–883, 903, 906, 908–909 |
| `crates/execution/src/fastpay_certificate_bound_tests.rs` | 3, 48, 62, 90, 103, 108, 112, 117–119, 121–122, 125–127, 138–140, 143, 145, 155, 174–175, 180–181, 183, 186, 198–199, 201–202, 213, 256, 268–269, 271, 275–280, 282, 289, 291, 294, 296, 300, 309, 311 |
| `crates/execution/src/fastpay_recovery_v2_tests.rs` | 71, 147, 214, 217–218, 229–231, 290, 445, 490, 545, 553–554, 564, 600–601, 603–605, 609–610, 615, 620, 627, 629, 634, 639, 655, 665, 687, 697, 699, 744, 759 |
| `crates/execution/src/issued_asset_ledger_helpers.rs` | 1417, 1687, 1721–1722 |
| `crates/execution/src/owned_transfer_recovery.rs` | 427, 435, 438, 440–441, 448, 450–451, 457, 478, 486, 489, 491–492, 499, 501–502, 508, 528, 530, 534, 536, 543, 545, 550, 552, 555–556, 561, 563, 567, 571, 580–581, 583–585, 588–589, 592, 596, 598, 602, 604, 611, 613, 618, 620, 623–624, 629, 631, 635, 639, 650–651, 653–654, 656–658, 661–662, 665, 670, 672–675, 688, 695, 697–700, 713, 719–720, 726, 731, 760–761, 763–766, 769–775, 777–778, 781, 789–790, 792–795, 798–804, 806–807, 810, 818, 820, 823–824, 831–832, 835–836, 851, 868, 874–875, 880, 885, 889, 891, 894, 904, 909–910, 914, 934–935, 939–943, 949, 953–954, 960, 966, 972, 998–999, 1001, 1006–1007, 1022, 1029, 1038, 1042, 1044, 1050, 1056, 1132–1135, 1142, 1144, 1148–1149, 1151–1152, 1165, 1168, 1173, 1175, 1241, 1294, 1296, 1298, 1301–1302, 1305, 1312–1314, 1317, 1321–1322, 1324, 1330, 1334, 1336–1337, 1349, 1363, 1365–1366, 1371, 1376, 1382–1383, 1390–1391, 1393, 1396, 1418, 1422, 1431–1432, 1435, 1451–1452, 1457, 1462–1466, 1472, 1476–1477, 1483, 1489, 1495, 1497, 1524–1525, 1527, 1532–1533, 1548, 1573, 1602, 1607, 1670–1671, 1684–1685, 1755–1756, 1760–1761, 1775, 1919, 1933, 1939, 1944–1945, 1959, 1973, 1979, 1981, 1989–1990, 1997, 2000–2002, 2018, 2034, 2048–2050, 2063, 2067–2069, 2077, 2079–2081, 2085–2087, 2096, 2106–2108, 2112, 2121, 2129, 2139–2140, 2142, 2146–2147, 2150–2152, 2155, 2169, 2174, 2184–2185, 2187, 2194, 2197, 2199, 2230, 2287, 2295, 2319, 2334, 2362, 2403, 2413, 2425, 2445, 2457, 2462–2464, 2480, 2490–2491, 2494–2495, 2522, 2537, 2599, 2689 |
| `crates/mempool_dag/src/lib.rs` | 443–444, 447, 453–454, 457, 462–463, 468 |
| `crates/node/src/account_tx_disk_index.rs` | 27, 241 |
| `crates/node/src/b23_facility_queries.rs` | 316 |
| `crates/node/src/b23_ingress_legacy_tests.rs` | 47 |
| `crates/node/src/batch_snapshot.rs` | 19, 126, 443, 601, 608, 618, 621, 624, 651, 722–723, 727, 729, 765, 770, 805, 820, 1085, 1088, 1103, 1137–1138, 1142, 1144, 1167, 1172, 1201, 1505, 1726, 1744, 1771, 3633, 3692, 3704, 3715, 3720, 3908, 3958, 3994, 4020–4021, 4178, 4209 |
| `crates/node/src/bin/pftl_swapd.rs` | 772, 976, 979, 981, 984, 986–989, 992, 1020–1023, 1029, 2885, 3048, 3110, 3121, 3127, 3136, 3138, 3143, 3150, 3157, 3159, 3164, 3167, 3197, 3206–3207, 3219, 3257, 3261, 3265, 3273, 3281, 3289, 3293, 3297, 3301, 3315, 3329, 3345, 3362, 3376, 3393, 3806 |
| `crates/node/src/block_clock_tests.rs` | 83–84, 94, 379, 385, 398, 401, 812, 819 |
| `crates/node/src/block_finality.rs` | 68, 234, 912, 932, 936, 942, 949, 960, 966, 977–980, 994, 1017, 1019–1020, 1029, 1031, 1034, 1041, 1045–1046, 1104, 2917, 3090, 3194, 3201, 3209, 3232–3233, 3278–3279, 3290, 3443, 3545, 3553, 3563, 3575, 3590, 3613, 3634, 3637, 3650, 3665, 3741, 3745, 3750, 3752–3753, 3757, 3763, 3770, 3778, 3781, 3792–3794, 3797, 3800–3801, 3804, 3811–3814, 3861–3863, 3869, 3871, 3873, 3879, 3890–3891, 3902, 3904, 3916–3917, 3925, 4332, 4342, 4349–4350, 4368, 4370, 4509, 4610, 4674, 4781, 4795, 5040, 5182, 5189, 5205, 5319, 5327, 5375, 5487, 5508, 5522, 5537, 5540, 5544–5547, 5554, 5620, 5637, 5658, 5661, 5683, 5708, 5730, 5751, 5756, 5787, 5854 |
| `crates/node/src/block_replay_wallet.rs` | 82, 288, 663, 731, 744, 1412, 1471, 1478, 1482, 1493, 1587, 1600, 1734, 2148, 2161, 2185, 2195, 2259–2260, 2268, 2271, 2673, 2682, 2701, 2704, 2714, 2726, 2729, 2770–2772, 2774, 2785, 2787–2788, 2790, 2801, 2806, 2823–2824, 2827, 2838, 2841, 2858, 2876, 2878, 2882, 2894, 2897, 2901–2902, 2905, 2908, 2923, 2929, 2936–2937, 2940, 2943, 2946, 2959–2960, 2970, 2973, 2976, 2984, 2995, 3001, 3008, 3012–3014, 3016, 3026, 3032, 3042, 3046–3049, 3054, 3058–3060, 3062, 3065–3066, 3068, 3082, 3085, 3093, 3096, 3099, 3128, 3131, 3182–3183 |
| `crates/node/src/consensus_artifacts.rs` | 23, 46, 64, 102, 127, 149, 170, 175, 206, 225, 241, 249, 263, 277, 304, 324, 329, 350, 406, 412–413, 449, 461, 468, 476, 479, 482, 488, 491, 494, 498–500, 504, 513, 515, 523, 526, 533, 548, 552, 570, 579, 583, 600, 612, 619, 627, 630, 633, 639, 642, 645, 649–651, 655, 664, 666, 674, 677, 679, 683, 708, 717, 721, 739, 743, 749, 752, 755–756, 761, 766, 768, 773, 778, 790, 794, 830, 837, 847, 856, 872, 886, 975, 987, 993, 996, 999, 1003–1005, 1009, 1013, 1015, 1018, 1026, 1029, 1032, 1036, 1039, 1041, 1057, 1062, 1070, 1075, 1089, 1310, 1334, 1355, 1375, 1379, 1394, 1444, 1472, 1499, 1525, 1532, 1547, 1646, 1664, 1666, 1673, 1684, 1687–1689, 1695, 1708–1710, 1719, 1728–1730, 1741, 1743, 1751–1754, 1766, 1770–1773, 1808, 1810–1811, 4913, 5069, 5884 |
| `crates/node/src/consensus_v2_delayed_certificate_tests.rs` | 24, 38, 97, 130, 139, 168 |
| `crates/node/src/consensus_v2_finality.rs` | 52, 62, 98, 102, 111, 121, 237, 331, 333–334, 359–360, 438, 443, 445–446, 450–451, 453–454, 464, 466, 468, 471, 644, 749 |
| `crates/node/src/execution_actions.rs` | 61, 66, 1313, 1854, 2495, 5055 |
| `crates/node/src/external_lane_export_proof.rs` | 294 |
| `crates/node/src/fastpay_committee_prepare.rs` | 158, 542 |
| `crates/node/src/fastpay_recovery_node.rs` | 7, 268, 277, 294, 297, 306, 310, 313, 326, 332, 341, 374, 390, 455–456, 506, 510, 536, 565, 577, 625–626, 919, 943, 1008, 1020, 1136, 1196, 1266–1267, 1280, 1282, 1305, 1307, 1325, 1338, 1340, 1366, 1374, 1405, 1449, 1481, 1543, 1668, 1671, 1690, 1717, 1723, 1725–1726, 1728, 1732, 1791, 1793, 1807, 1820, 1822–1823, 1825, 1829, 1860, 1862, 1881, 1883, 1894, 1907, 1909–1910, 1912, 1916, 2015, 2054, 2060, 2064, 2067, 2136–2138, 2152, 2196–2197, 2230, 2263, 2346, 2444, 2518, 2523, 2526, 2530, 2538, 2570, 2574–2575, 2579, 2617, 2619, 2621, 2626–2628, 2630, 2632, 2652, 2662–2663, 2670–2675, 2680, 2697, 2702–2709, 2714, 2728, 2730, 2738, 2744, 2749, 2753, 2756, 2767, 2790, 2796, 2802, 2806, 2809, 2824, 2829, 2833, 2836, 2839, 2852, 2858, 2865, 2867, 2871, 2873, 2877, 2881–2882, 2890, 2892, 2896, 2919–2920, 2922, 2936, 2942–2943, 2946, 2971, 2976, 2980, 2983, 2985, 2990, 2994–2995, 3003, 3005, 3009, 3032–3034, 3036, 3050, 3056–3057, 3060, 3085–3086, 3088–3089, 3095, 3101, 3104, 3107, 3109–3110, 3117, 3123, 3125–3127, 3130, 3132, 3134, 3138, 3146–3147, 3204, 3206, 3208, 3212, 3214, 3220, 3226, 3233, 3239, 3243, 3247, 3282, 3322, 3362, 3469, 3472, 3499–3501, 3505, 3515, 3517, 3525–3530, 3534, 3544, 3547 |
| `crates/node/src/fastpay_rpc_v2.rs` | 6, 11–12, 39–40, 621, 631, 751, 793, 1022, 1052, 1145–1146, 1253, 1256 |
| `crates/node/src/governance.rs` | 1520, 1542, 1545–1546, 1549, 1552, 1559, 1562, 1565, 1569, 1597, 1602, 1605, 1610–1611, 2776, 2779, 2783, 2790, 2793, 2806, 2842–2843, 2847, 2849, 2911, 2916, 2945 |
| `crates/node/src/history.rs` | 415, 484, 939, 1246, 1289, 1308, 1313, 1491, 1612, 1621, 1631, 1943, 2228, 2499–2500, 2510, 2576–2577, 2587 |
| `crates/node/src/lib.rs` | 334, 454, 642, 681 |
| `crates/node/src/lifecycle_queries.rs` | 95–96, 98, 2095, 2099, 2111, 2115, 2124, 2140, 3985, 4265, 4277 |
| `crates/node/src/main_parts/cli_dispatch.rs` | 40–41, 125–126, 130, 160, 568, 702–703, 708 |
| `crates/node/src/main_parts/cli_dispatch_parts/group_05.rs` | 1780, 2489, 2753, 3353, 3513 |
| `crates/node/src/main_parts/tests/pq_rehearsal_inventory.rs` | 19, 21–22, 25–26 |
| `crates/node/src/main_parts/tests/rpc_serve_request_tests.rs` | 820, 938, 944, 947, 955, 988, 992, 1007, 1009, 1011–1012, 1015, 1020, 1024–1025, 1033, 1038, 1057, 1062, 1096, 1107 |
| `crates/node/src/market_bridge.rs` | 5 |
| `crates/node/src/mempool_proposals.rs` | 12, 34, 1626, 1628, 1929, 2342–2343, 3534, 4078, 4422, 4426, 4430, 4433, 4441, 4481, 4485, 4488, 4503, 4505, 4507, 4557, 4561, 4565, 4568, 4575, 4577, 4579, 4640, 4645, 4650, 4653, 4657, 4670, 4694, 4696, 4698, 4781, 4788, 4792, 4795, 4799, 4801, 4803, 4851, 5331, 5537, 5667, 5781, 5958, 6177 |
| `crates/node/src/node_types.rs` | 3491, 3507, 3518, 4186, 4189, 4340, 4369, 4371, 4375, 4434, 4437–4438 |
| `crates/node/src/private_action_admission.rs` | 75, 78–79, 168–169, 399, 705, 998–999 |
| `crates/node/src/rpc_cli.rs` | 1292, 1300, 1305, 1312, 1391, 1399, 1610, 1625, 1628, 1642, 1686, 1701, 1704, 1718, 1796, 1805, 1827, 1847, 1868, 2895, 2898, 2902, 2911, 4737, 4739, 5019, 5021, 5093, 5118, 5397–5398, 5420, 5422, 5432, 5473–5475, 5748, 5859–5860 |
| `crates/node/src/rpc_dispatch.rs` | 53, 709 |
| `crates/node/src/shielded_batch_actions.rs` | 606, 1564, 1567, 1594, 1631–1632, 1636, 1638, 1667, 1672, 1701 |
| `crates/node/src/state_commitment.rs` | 544, 599, 656, 760, 801–802, 1295, 1629, 1631, 1642, 1644, 1656, 1671, 1707, 1723–1724, 1734, 1742, 1766, 1774, 1782, 1790, 1798, 1802–1803, 1816, 1824, 1828, 1830, 1832, 1836, 1838, 1840, 1964, 2000–2001 |
| `crates/node/src/storage_commit.rs` | 162, 1735, 1737, 1742, 1759, 1761, 1768, 1805, 1919, 2139, 2218, 2307–2308, 2315–2316, 2341, 2349, 2354, 2382, 2386, 2393, 2400, 2461, 2466, 2639, 2675, 2739, 2810, 2825, 2828, 2992, 3315, 3387, 3505, 3535, 3555 |
| `crates/node/src/storage_migration.rs` | 155, 324, 425, 480, 536, 550 |
| `crates/node/src/tests/account_tx_commit_index.rs` | 284 |
| `crates/node/src/tests/account_tx_exchange_history.rs` | 305, 538 |
| `crates/node/src/tests/asset_orchard_ingress_binding_tests.rs` | 2539, 2581 |
| `crates/node/src/tests/atomic_swap_consensus.rs` | 460, 1933, 1954, 1957–1959 |
| `crates/node/src/tests/consensus_history.rs` | 22–23, 33, 108, 1366, 1372, 1375, 1388, 1393, 1411, 1424, 1436, 1438, 1444, 1448, 1466, 1475, 1489, 1541, 1551–1553, 1566, 2010, 2023, 2060–2061, 2069–2076, 2078, 2081, 2085, 2087–2088, 2095–2096, 2098–2100, 2102, 2109, 2126, 2143, 2152, 2243, 2251, 2264, 2309, 2312, 2342, 2360, 2364, 2412, 2422–2425, 2427–2428, 2431, 2445, 2450, 2469, 2478–2481, 2486–2487, 2763, 3080, 3090–3093, 3657, 3661, 3667, 4201, 4206, 4213, 4226, 4402–4403, 4552–4553, 4567, 4580, 4620, 4628, 4645, 4675, 4689, 4697–4698, 4726, 4728–4729, 4735, 4738, 4743, 4827–4828, 4838 |
| `crates/node/src/tests/external_lane_amendment_tests.rs` | 49, 287, 316, 326, 338 |
| `crates/node/src/tests/external_lane_export_tests.rs` | 660, 1559, 1575–1579, 1611–1612, 1614, 1619, 1625, 1629, 1636–1637, 1642, 1645–1646, 1651, 1656, 1666, 1687–1688, 1690, 1695–1696, 1722, 1855 |
| `crates/node/src/tests/fastpay_commitment_versions.rs` | 31, 35–38, 40, 43, 46–47, 49, 58–59, 72, 74, 76 |
| `crates/node/src/tests/fastpay_committee_any_size.rs` | 72, 171, 451–453, 901, 911, 913, 923, 926 |
| `crates/node/src/tests/fastpay_committee_rules_v1.rs` | 426, 435, 439 |
| `crates/node/src/tests/fastpay_fence_status_tests.rs` | 5, 104, 121, 127, 156, 184, 200–201, 206, 212–213, 217 |
| `crates/node/src/tests/fastpay_non_signer_anchor.rs` | 248, 255, 258, 267, 271, 282, 291, 296–297, 299, 312, 323, 325, 390, 392, 403, 407, 424, 451, 453, 455 |
| `crates/node/src/tests/fastpay_payment_safety.rs` | 78, 346, 371, 385, 954, 960–961, 985–986, 988–989, 992, 1008, 1012, 1014, 1016–1018, 1087, 1120–1121, 1126, 1130, 1134, 1146, 1154, 1327, 1368–1370, 1386, 1420, 1424, 1440, 1453, 1493, 1497, 1500, 1509–1510, 1570, 1581, 1585, 1609, 1611, 1615, 1632, 1634–1635, 1657, 1664–1665, 1673, 1698, 1705, 1709–1711, 1716, 1720, 1728, 1776, 1781, 1784, 1989, 1996, 1998, 2005, 2010, 2021, 2058, 2060–2061, 2063, 2084, 2095, 2099–2100, 2144, 2147, 2216, 2222, 2229, 2260, 2281, 2286, 2290, 2293, 2327, 2365, 2534, 2540, 2542–2544, 2570–2571, 2577, 2579–2580, 2584, 2661, 2698, 2708, 2710, 2720–2721, 2723, 2731, 2735, 2755, 2769, 2776, 2826, 2829–2830, 2840, 2901, 2912–2913, 3037, 3050, 3157–3158, 3160–3162, 3172, 3175, 3177, 3200, 3220, 3224, 3230, 3241, 3261, 3269, 3279, 3283, 3326, 3335, 3353, 3357, 3372, 3378, 3384, 3395, 3402, 3413, 3418, 3424–3425, 3429, 3456, 3467–3469, 3534, 3537, 3544, 3581, 3592, 3682, 3696, 3727, 3737, 3830, 3842, 3847, 3851, 3869, 3901, 3919, 4033, 4045, 4095–4096, 4108, 4114, 4117, 4125, 4134, 4191, 4334–4335, 4340, 4353 |
| `crates/node/src/tests/genesis_external_lane_tests.rs` | 108, 134, 148, 201, 345, 369, 379, 630, 745, 1071–1072, 1469, 1502, 1566–1567, 1577, 1625, 1636, 1853, 1880, 1989, 2496, 2749, 2782 |
| `crates/node/src/tests/genesis_native_supply_100b_tests.rs` | 242 |
| `crates/node/src/tests/governance_history_manifest_tests.rs` | 922, 1072, 3836 |
| `crates/node/src/tests/helpers_orchard_transfer_escrow.rs` | 900–902, 906, 1168–1169, 1174, 1179–1180, 1182, 1187–1188, 1281, 4369, 4449 |
| `crates/node/src/tests/live_committee_derivation.rs` | 10, 77, 124, 195 |
| `crates/node/src/tests/owned_objects_cursor_tests.rs` | 363, 416, 422, 440, 444 |
| `crates/node/src/tests/owned_objects_inventory_revision_tests.rs` | 2, 24, 82–83, 87, 94, 101, 107, 115, 121, 129–130, 170, 172, 211, 351, 357–358 |
| `crates/node/src/tests/pq_wallet_merge.rs` | 1, 247 |
| `crates/node/src/tests/replicated_state_activation.rs` | 127, 130, 185, 675, 807, 838, 1092 |
| `crates/node/src/tests/rpc_read_summary_commit_tests.rs` | 253 |
| `crates/node/src/tests/signer_committee_rotation_dry_run.rs` | 430, 439 |
| `crates/node/src/tests/snapshot_deployment.rs` | 681, 684–685, 947, 949, 954, 958, 962, 967, 982, 984, 2077–2079, 2089, 2129, 2140–2141, 2153, 2165, 2228, 2232–2233, 2248, 2268, 2272, 2308, 2322, 2347–2349, 3336, 3349, 3413, 3417, 3470, 3474 |
| `crates/node/src/tests/train_a_integration_tests.rs` | 9, 11, 15, 389–390, 392, 397, 401, 410, 433, 485, 495, 547, 557, 646, 654 |
| `crates/node/src/tests/transfer_fee_quote_pending_recipient.rs` | 328, 385, 391, 395 |
| `crates/node/src/transport_protocol.rs` | 1158, 1184, 1231, 1259–1262, 1266–1267, 1329, 1432, 1910–1912, 1914, 1916–1919, 1922–1926, 1936, 1949–1953, 1958, 1964–1968, 2093, 2122–2124, 2128, 2167, 2190, 2192, 3035, 3047, 3073–3074, 3090, 3099–3100, 3116, 3149, 3151–3152, 3299–3300, 3321, 3323–3324, 3327, 3344, 3346–3347, 3418, 3540, 3542, 3551, 3555, 3586, 3588–3589, 3592, 3595, 3603–3604, 3611, 3613–3616, 3619–3620, 3636, 3648, 3650, 3660, 3664, 3691, 3693–3694, 3703, 3707, 3748, 3750, 3759, 3763, 3842, 3844–3845, 3847, 3859, 3893, 3996, 4002–4005, 4007–4008, 4016, 4075, 4083, 4100, 4106, 4109, 4112, 4115, 4127, 4137, 4181, 4183–4184, 4194, 4198, 4267, 4269–4270, 4279, 4283, 4334, 4336–4337, 4347, 4351 |
| `crates/node/src/transport_runtime.rs` | 356, 360, 366, 410, 425, 477, 485, 492, 557, 570, 1769, 1933, 1935, 1946, 2279, 2281, 2332, 2340, 2343, 2350, 2556, 2580, 2583, 2812, 3060, 3063, 3065, 3067–3068, 3692, 3769, 4106, 4517, 4608, 4610, 4617–4619, 4857, 4915, 5129, 5185, 5190, 5193–5195, 5199, 5201, 5203–5204, 5208–5210, 5216–5218, 5256, 5258, 5366, 5378, 5595, 5610, 5682, 5687, 6223, 6810, 6813, 6867, 6870, 6877, 6883, 6890, 6910 |
| `crates/node/src/validator_loop_tests.rs` | 284, 865, 1586, 1627, 1662, 1664, 1676, 1680, 1708, 1711, 1720, 1739, 1748, 1937, 1948, 2016, 2116, 2697, 3587, 3627, 3632, 3715, 3964, 4004, 4015, 4023, 4074, 4096, 4100 |
| `crates/node/src/validator_signer_guard/fastpay.rs` | 19–20, 32, 266, 445, 450 |
| `crates/node/src/validator_signer_guard/tests.rs` | 341, 374, 403, 680, 691, 1335, 1342, 1362, 1475, 1519, 1521, 1534, 1544, 1591, 1602, 1608, 1630, 1634, 1696, 1837 |
| `crates/node/src/vote_locks.rs` | 609, 795 |
| `crates/node/testdata/pfeth-reserve-replay/synthetic-series-ledger.json` | 118 |
| `crates/node/tests/b23_facility_reads.rs` | 257, 267 |
| `crates/node/tests/exchange_rpc_history.rs` | 197 |
| `crates/node/tests/fastpay_default_rpc.rs` | 432 |
| `crates/node/tests/validator_signer_six_chain.rs` | 159, 443–444, 528, 1186, 1189, 1292–1293, 1299, 1304, 1324, 1343 |
| `crates/pfusdc_proofs/src/tests.rs` | 196, 213, 376, 386 |
| `crates/rpc_sdk/src/main.rs` | 1239, 1812, 1835, 1839, 1842–1844, 1846–1848, 1853, 1856–1858, 1860–1862, 1869, 1886, 1889, 1891, 1901, 1904, 1906, 1915, 1917, 1920, 1924, 1929, 1932–1934, 1942, 1949, 1952–1954, 1988, 2594, 2601, 2603, 2925, 2949, 3116, 3368, 3460, 3476, 3482–3483, 3485–3486, 3488, 3505, 3542, 3561–3563, 3585–3586, 3615, 3631, 3636–3637, 3677, 3757, 3780–3781, 3788, 3830, 3846–3847, 3866–3867, 3884–3885, 3902–3903, 3934, 4118–4119, 4135, 4158, 4199–4200, 4217–4218 |
| `crates/rpc_sdk/src/owned_certificate_tests.rs` | 4, 37, 39, 57, 68, 70, 86, 103–105, 108, 114–115, 119, 140, 148, 154, 161, 164, 180, 182, 187, 191, 196, 205–207, 209–210, 214–215, 217, 230, 232, 236, 245–246, 249, 252, 258–261, 264, 269, 271, 274, 276, 279, 286–288, 291, 295, 298–299, 302, 304, 307, 313–314, 320, 325, 332, 344, 346, 354, 356–357, 359, 361–362, 371, 381, 383–384, 386–387, 397–398, 400–401, 404, 407, 412, 416, 427–438, 443, 448, 456–457, 460–461, 463, 468 |
| `crates/rpc_sdk/src/owned_objects_tests.rs` | 600, 626, 629 |
| `crates/rpc_sdk/src/owned_recovery_status_tests.rs` | 4–5, 8, 19, 54–55, 66–71, 73, 76, 79, 88–89, 95–96, 100, 103, 176, 226, 234, 245, 254–255, 261, 263, 265–267, 270, 275, 311, 354 |
| `crates/rpc_sdk/src/protocol_requests.rs` | 252, 256, 496 |
| `crates/rpc_sdk/src/protocol_response_helpers.rs` | 201, 364–365, 367, 375, 623, 639–642, 822, 826, 865–867, 891, 893, 897, 899–900, 905–907, 909–910, 913, 917 |
| `crates/rpc_sdk/src/response_validation.rs` | 2895, 2953, 2955–2958, 2980, 3008, 3025, 5999, 6480, 6494, 6578, 6580, 6585, 6603, 6622–6623, 6789–6790, 6792, 6794, 6801, 6803, 6805–6806, 6810, 6814, 6819, 6824, 6828, 6832, 6835, 6839, 6844, 6850–6851, 6855, 6859, 6861, 6866, 6870, 6874–6875, 6878, 6883, 6888, 6891, 6896, 6898, 6900, 6902, 6906–6908, 6910–6913, 6915–6917, 6922 |
| `crates/rpc_sdk/tests/cli_owned_certificate.rs` | 11, 23, 29, 60, 81, 112–113, 140, 149, 161, 164, 174, 183, 189–190, 195, 234, 248, 257–258, 272, 297, 303–304, 310, 316, 322, 340 |
| `crates/storage/src/bin/transactional_crash_fixture.rs` | 55–56, 66 |
| `crates/storage/src/lib.rs` | 52–53, 566, 569, 574, 3893–3894, 3904 |
| `crates/storage/src/transactional.rs` | 19, 82, 87, 89, 101, 113–115, 587, 591, 598, 624, 641–642, 660, 665–666, 678, 847, 854, 863, 903, 938, 1120, 1123, 1125, 1132, 1135–1138, 1141, 1156, 1159–1162, 1165, 1479, 1502, 1511–1512, 1514, 1516–1517, 1522–1524, 1530, 1536–1538, 1553, 1778, 1789, 1809, 2091, 2111, 2131, 2195, 2225–2226, 2279–2280, 2306–2307, 2342, 2349–2350, 2354, 2364, 2366, 2534–2535, 2538, 2547, 2562–2563, 2567, 2577, 2579, 2592–2593, 2599, 2601–2603, 2614, 2622, 2624–2626, 2637, 2791, 2801, 2820, 3196, 3200, 3239, 3242, 3246, 3552, 3666, 3723–3724, 3726, 3728–3730, 3734, 3738–3740, 3774, 3891–3892, 3894–3898, 3902, 3908, 3913–3916, 4155, 4447, 4449–4450, 4456, 4458–4459, 4465–4466, 4469–4470, 4477–4478, 4700–4701, 4711, 4724, 4729, 4760–4761, 4763, 4768, 4772, 4885, 4956, 5134, 5212, 5216, 5242, 5262, 5301, 5310, 5317, 5326, 5344, 5346, 5375, 5386, 5390, 5397, 5399–5400, 5411, 5426, 5442, 5465, 5483, 5485, 5509, 5521, 5523, 5533, 5537, 5556, 5565, 5572, 5576, 5584, 5602, 5608, 5612, 5621, 5630, 5646, 5669, 5673, 5682, 5698, 5708, 5713, 5723, 5937, 5945, 5958–5959, 5961, 5969–5970, 5981, 6001, 6120, 6321, 6437, 6652, 6745, 6813, 6820, 6828, 6837, 6842, 6881 |
| `crates/storage/src/transactional/canonical_export.rs` | 177, 257 |
| `crates/storage/src/transactional/export.rs` | 28, 41 |
| `crates/storage/src/transactional/fastpay_index.rs` | 6–7, 12, 21, 25, 29, 38, 55, 60, 67, 81, 88, 91, 104–106, 112, 118, 127, 136, 138, 141, 147, 156, 169, 177, 180–181, 184, 199–201, 207, 213, 223, 231, 233, 236, 242, 251 |
| `crates/storage/src/transactional/tamper_tests.rs` | 401, 480 |
| `crates/storage/tests/transactional_process_crash.rs` | 78 |
| `crates/types/src/b23_ingress_legacy.rs` | 8 |
| `crates/types/src/core_chain.rs` | 240, 379, 929, 940 |
| `crates/types/src/external_lane_export_type_tests.rs` | 130, 133, 135, 137, 141, 143 |
| `crates/types/src/external_lane_type_tests.rs` | 314, 738, 744, 753, 776–777, 1125–1126, 1143, 1146, 1280 |
| `crates/types/src/external_lane_types.rs` | 2079 |
| `crates/types/src/fastpay_recovery_types.rs` | 1, 4–5, 7, 47, 50–52, 113, 291, 395, 858–859, 1009, 1047, 1052, 1056, 1059, 1064, 1071–1072, 1141, 1152, 1154, 1165, 1213, 1218, 1286, 1303–1304, 1310–1311, 1317–1318, 1324, 1326, 1328–1330, 1332, 1338, 1340–1342, 1344, 1352, 1421, 1427, 1430, 1432, 1445–1446, 1452–1453, 1456, 1467, 1476, 1484, 1494, 1501, 1504, 1509, 1511, 1516, 1518, 1544, 1550–1551, 1553–1555, 1558, 1562–1564, 1572–1573, 1576, 1592–1593, 1604, 1612, 1621–1622, 1634, 1636, 1638, 1640–1641, 1643, 1648, 1657, 1771, 1822, 1867, 1875, 1906, 1965, 2296–2297, 2352–2353, 2361–2362, 2366, 2368, 2372, 2374–2375, 2379, 2400, 2404, 2447–2450, 2454, 2457, 2461–2462, 2465, 2467, 2472, 2480–2483, 2485, 2488, 2490, 2494, 2502, 2505–2506, 2508, 2512, 2562–2565, 2569, 2572, 2577, 2582, 2584, 2588, 2625–2626, 2628, 2633–2634, 2677, 2720, 3018, 3048 |
| `crates/types/src/fastswap_types.rs` | 205, 361, 460, 606, 787, 790, 792–793, 795–796, 955, 957, 959, 961–964, 975, 977–978, 981, 1363, 1386, 1393, 1406, 1495, 1725, 1771, 1911, 1966, 1968–1971, 1980, 1982–1984 |
| `crates/types/src/market_nav_asset_types.rs` | 3827, 3829, 4040–4041, 4102–4103, 4165–4166, 4223–4224, 4286–4287, 4344–4345 |
| `crates/types/src/pfusdc_bonded_ingress_types.rs` | 79, 85, 91, 796, 801, 807 |
| `crates/types/src/pfusdc_tier4_types.rs` | 350, 451, 1214–1215, 1218–1219, 1222, 1281, 1283 |
| `crates/types/src/shielded_bridge_governance.rs` | 2309, 3028, 3483 |
| `crates/types/src/tests.rs` | 557–558, 563–564, 3511, 3519, 3922, 3925, 3932 |
| `deployments/a666-mainnet-20260727/12-opening-export-proof-snapshot/snapshot_manifest.json` | 103 |
| `deployments/a666-source-route-20260907/source.patch` | 60, 947, 955, 982 |
| `deployments/combined-fastpay-20260928/README.md` | 5, 44, 67, 77, 79, 83, 88 |
| `deployments/combined-fastpay-20260928/observed/live-fix-check.json` | 4, 38, 50, 62, 74, 86, 105, 173, 268, 288 |
| `deployments/combined-release-20260915/logs/wallet-proxy-test.log` | 9–10 |
| `deployments/combined-release-20260915/logs/workspace-test-optimized.log` | 634 |
| `deployments/combined-release-20260915/logs/workspace-test.log` | 516, 1917, 1933 |
| `deployments/release-repair-20260916/logs/workspace-tests.log` | 266, 1660, 1676 |
| `deployments/release-repair-20260916/measure_retained_commitments.rs` | 1, 8–9, 11–12, 40–43 |
| `deployments/release-repair-20260925/canary-backup-1036/logs/r4-evidence-unsigned.sha256` | 6 |
| `deployments/release-repair-20260925/canary-backup-1036/logs/remote-unsigned.sha256` | 6 |
| `deployments/release-repair-20260925/canary-backup-1036/logs/rsync.stdout` | 8 |
| `deployments/release-repair-20260925/canary-backup-1036/result.json` | 66 |
| `deployments/release-repair-20260925/canary-backup-1036/result_json.py` | 42 |
| `deployments/release-repair-20260928/logs/full-workspace-tests.stdout` | 634, 2090, 2106 |
| `docs/architecture/genesis-external-lanes.md` | 72, 96, 127, 188, 211–212, 219, 230, 232, 271 |
| `docs/architecture/settlement-lanes.md` | 13–15, 29, 41, 45–46, 49, 52, 55, 61, 64, 66, 78, 85 |
| `docs/architecture/state-and-storage.md` | 143, 147, 152, 162–163, 165, 170, 233 |
| `docs/architecture/storage-scaling-fix-spec.md` | 33, 102, 106, 152, 254 |
| `docs/handoffs/2026-09-25___postfiatchad__fastpay_down_stale_committee.md` | 57 |
| `docs/handoffs/2026-09-29___dravlic__near_intents_research_wallet_flows_reviewed_and_live_funds_readiness.md` | 266, 274, 276–277, 429 |
| `docs/handoffs/2026-09-30___dravlic__fastpay_resume_repaired_wallet_caps_and_log_checks.md` | 14–16, 40, 53, 67 |
| `docs/handoffs/2026-10-19___dravlic__storage_regression_campaign_on_the_running_code.md` | 34, 58 |
| `docs/handoffs/2026-11-26___dravlic__merged_changes_read_repairs_open_and_proving_window_checked.md` | 123 |
| `docs/handoffs/2026-11-28___antigravity__fastpay_r8_zero_redb_hot_path_and_docs.md` | 54–55, 57–58, 61, 76, 83–84 |
| `docs/handoffs/2026-12-02___dravlic__one_validator_off_on_six_machines_and_the_overnight_changes_checked.md` | 72 |
| `docs/handoffs/2026-12-03___dravlic__sixteen_validators_stop_on_separate_machines_the_compact_vote_and_the_read_summary.md` | 49, 55–56, 68, 110, 118, 142 |
| `docs/handoffs/2026-12-04___dravlic__the_slowdown_measured_35_validators_without_a_stop_and_the_compact_vote_merged.md` | 8, 51, 54, 124, 153, 180, 194–195 |
| `docs/integrate/exchange-guide.md` | 31, 103, 124, 173, 176, 192 |
| `docs/integrate/fastpay-for-agents.md` | 6, 8, 49–50, 65–66, 73, 75–78, 144, 170 |
| `docs/plans/active/g4-regression-deployed-release-20261019.md` | 105, 125, 223 |
| `docs/plans/active/next-validator-release-plan-20261101.md` | 122, 137 |
| `docs/plans/active/next-validator-release-plan-20261115.md` | 74, 105, 115 |
| `docs/python/wallet-functions.md` | 22, 72, 77 |
| `docs/review/signer-committee-rotation-dry-run-20261005.md` | 49–50, 58, 79, 86, 114 |
| `docs/review/types-state-commitment-review-20260915.md` | 15, 19, 21, 41 |
| `docs/rpc/methods.md` | 36, 169, 252, 256, 259, 276–277, 279, 299, 328, 338 |
| `docs/runbooks/fastpay-committee-next-epoch.md` | 36 |
| `docs/runbooks/rpc-method-inventory.json` | 434, 1984, 2144 |
| `docs/runbooks/rpc-method-inventory.md` | 77, 174, 184 |
| `docs/specs/consensus-compact-vote-v1.md` | 4, 16, 18, 34–36, 45, 49, 61, 65, 71–73, 75–79, 82, 88–89, 91–92, 94–96, 98, 100–104, 112–113, 122–124, 126, 128–129, 153, 172, 185, 202, 204, 208–210, 218, 230, 232, 242–244, 247–249, 252, 279, 281, 304, 311, 319–324, 326, 338, 341, 343, 349, 351, 355–356, 360–361, 363–364, 366, 370–372, 376, 385, 389, 391, 400, 417, 428–430, 432, 435–436, 464, 466–467, 470, 474 |
| `docs/specs/fastpay-checkpoint-restore-prerequisite-20260925.md` | 55, 120, 138, 169–170, 213, 259, 268, 301, 339, 346 |
| `docs/specs/fastpay-payment-recovery-v1.md` | 11, 13, 21, 33, 35, 62, 88, 103, 109, 116–117, 127, 129, 132, 135, 138, 140, 157, 160, 162, 178–180, 188–189, 193, 200, 211, 214, 217, 230, 265, 268, 274, 286, 296, 312, 314, 317, 319, 333 |
| `docs/specs/fastpay-transactional-read-view-repair-20260925.md` | 8, 15, 33, 37, 41, 57–58, 61, 63, 100, 107, 115, 131, 149, 155 |
| `docs/specs/improving-fastpay-latency.md` | 9, 24, 28, 30, 34, 46–47, 71, 82, 84, 86, 93, 95, 101–102, 105, 113, 116–119, 137, 143–145, 153–155, 157–158, 161–162, 181, 208, 218, 225, 235, 239, 241 |
| `docs/specs/network-benchmark-v1.md` | 70, 86, 97 |
| `docs/specs/release-history-compatibility-20260916.md` | 9, 17, 34, 36, 52 |
| `docs/status/A666-NESTED-C3-SEMANTIC-AUDIT-20260808.json` | 3699, 4845, 4890, 5052, 5230, 5504, 6035 |
| `docs/status/OPEN-SOURCE-PRODUCTIONIZATION-LAB-BOOK-20260716.md` | 75, 95, 112, 295, 348, 378, 386, 402, 433, 520, 538–539, 632, 732, 736–737, 747, 750, 761, 1280, 1285, 1517, 1597, 1785, 1792, 1823, 1861–1862, 1886, 1888, 1891, 2044, 2079, 2102, 2174, 2353, 2682, 2684, 2782, 2930, 2939, 2957, 3024, 3028, 3030, 3041, 3043, 3062, 3065, 3069, 3072, 3078, 3085, 3185, 3289–3290, 3424, 3431, 3670, 3696, 3763 |
| `docs/status/fastpay-effect-anchoring-fix-20260928.md` | 17–18, 22–24, 26, 30, 33, 39–40, 48–49, 69, 71, 82 |
| `docs/status/handoff-2026-11-26.md` | 37–38, 40 |
| `docs/wallets/fastpay-inventory-ordering.md` | 22, 25, 36 |
| `docs/wallets/web-wallet.md` | 78, 144, 234, 330, 332, 373, 582–583, 591 |
| `formal/lean/fastpay-v3/FastPayV3/Attestation.lean` | 15, 71, 75, 94, 123, 174, 176, 179, 197, 217, 245, 261, 364, 421, 447, 451 |
| `formal/lean/fastpay-v3/FastPayV3/Bugs.lean` | 66, 73, 99, 140, 145, 155, 179, 243, 269, 274, 297 |
| `formal/lean/fastpay-v3/FastPayV3/Conservation.lean` | 313, 349, 359, 395, 405, 515, 587 |
| `formal/lean/fastpay-v3/FastPayV3/FixedSpec.lean` | 35, 61, 69–72, 157 |
| `formal/lean/fastpay-v3/FastPayV3/Liveness.lean` | 9, 11, 19, 23, 42, 75–76, 94, 231–232, 273, 349, 407, 426 |
| `formal/lean/fastpay-v3/FastPayV3/Quorum.lean` | 278, 346, 367 |
| `formal/lean/fastpay-v3/FastPayV3/Safety.lean` | 467, 560, 868, 871, 887, 890, 935, 940 |
| `formal/lean/fastpay-v3/FastPayV3/StateMachine.lean` | 68, 71, 93, 104, 301, 304, 314, 329, 334, 337, 353–354, 357, 365, 368, 384–385, 388, 417–418, 422, 427, 449, 452, 480–481, 484–485, 487, 489, 499–500, 510, 512, 530–531, 535, 543, 545, 549, 571, 574, 577, 610–611, 613, 616–617, 619, 621, 637–639 |
| `formal/lean/fastpay-v3/FastPayV3/Types.lean` | 159–160, 180, 186, 192, 195, 201, 207, 215, 232 |
| `formal/lean/fastpay-v3/Main.lean` | 17, 32, 79, 95, 104, 173 |
| `formal/lean/fastpay-v3/README.md` | 20–21, 34, 37, 39, 42, 47, 64, 105 |
| `formal/lean/fastpay-v3/lean-check.toml` | 122–127, 246, 273 |
| `ops/release6/copy-state.sh` | 18 |
| `ops/withdraw/fixture_consensus.rs` | 171, 188 |
| `programs/pfusdc-eth-mainnet-ingress/src/b23_ingress_tests.rs` | 88–89, 94–95 |
| `python/postfiat_rpc/client.py` | 298, 305, 351, 1424, 1471–1473, 1501–1503, 1715, 3840 |
| `python/postfiat_rpc/wallet.py` | 188, 1449, 1456–1457, 1463, 1485, 1508–1510, 1512, 1643, 1649–1650, 1652, 1731, 1739, 1776, 1778, 1783, 1809, 1816, 1818–1819, 4809, 5490, 5543, 5545, 5549, 5561, 5565, 5568–5569, 5571, 5583, 5663, 5668, 5677 |
| `python/tests/test_client_read_wrappers.py` | 462, 469, 472–475, 480, 499, 536 |
| `python/tests/test_wallet.py` | 2900, 3233, 3235, 3245, 3250, 3415, 3592, 3614–3617, 3680, 3695–3698, 3772, 3863, 3955, 3988, 4015, 4052, 4089, 4105, 4120, 4145, 4155, 4211, 4213, 4726, 4895–4896, 4919, 4927, 4931, 4943, 4963, 4983, 4996, 5009, 5021, 5071, 5111, 5155, 5164, 5333 |
| `scripts/block-byte-account` | 18, 25, 105, 119–121, 135, 137–138, 163, 167, 169, 198, 212, 234 |
| `scripts/test-rpc-method-inventory` | 301, 303 |
| `tools/x402-facilitator/README.md` | 16, 31–32, 44, 47, 50, 123, 139, 143 |
| `tools/x402-facilitator/chain-adapter.js` | 9, 28, 113, 345, 426, 644, 654, 656, 716, 837 |
| `tools/x402-facilitator/fastpay-rpc-v2.js` | 8–9, 17–18, 265, 271, 276–278, 282, 285, 417, 422–423, 434, 461–462 |
| `tools/x402-facilitator/native-chain.js` | 3, 19–20, 25, 361, 373, 504 |
| `tools/x402-facilitator/test_x402_chain_adapter.js` | 53, 65 |
| `tools/x402-facilitator/test_x402_native.js` | 232–233 |
| `tools/x402-facilitator/test_x402_w1_latency.js` | 5, 7, 10, 138, 180, 188, 323 |
| `tools/x402-facilitator/test_x402_w3_w4_straggler.js` | 6, 96, 132, 213 |
| `wallet-proxy/fastpay-certificate-outbox.js` | 7–10, 43, 46, 52, 57, 61, 63, 94, 102, 105, 132, 136, 140, 144, 149, 157, 168, 172, 195, 199, 205, 215, 237, 250, 316, 385, 412 |
| `wallet-proxy/proxy-test-fixture.js` | 104 |
| `wallet-proxy/rpc-routing.js` | 26–27, 102, 1648, 1696, 1710, 1723, 2149, 2151, 2154–2155, 2158, 2163, 2165, 2167, 2170, 2175, 2183, 2192, 2194–2195, 2199–2200, 2207, 2216–2217, 2220–2221, 2244, 2284–2285, 2319, 2327, 2329, 2359, 2399, 2402, 2406, 2411, 2416, 2419, 2423–2425, 2428, 2430, 2438, 2443, 2445–2448, 2458, 2467, 2484, 2486, 2491, 2494, 2496, 2543, 2566–2568, 2570–2571, 2578, 2580, 2585, 2587–2588, 2591–2592, 2596–2599, 2603, 2755–2756, 2828, 2848 |
| `wallet-proxy/server.js` | 16, 883–887, 923–924, 968–969, 1051, 1116, 1940, 2150 |
| `wallet-proxy/test_fastpay_certificate_finality.js` | 80–81, 91, 106, 115 |
| `wallet-proxy/test_fastpay_certificate_outbox.js` | 6, 9, 13, 25, 32, 40, 59, 66, 76, 97, 99, 108, 112 |
| `wallet-proxy/test_fastpay_committee_quorum.js` | 167, 198, 240–241, 309, 327, 340, 349, 385, 412, 444, 453, 528, 559–560, 569, 585, 651, 685–686, 697, 701, 725, 1098 |
| `wallet-proxy/test_fastpay_quorum.js` | 51, 98, 138, 143 |
| `wallet-proxy/test_fastpay_route_warmup.js` | 79 |
| `wallet-proxy/test_fastpay_v3_certificate_finality.js` | 56, 60–61, 81, 85, 106–108, 112, 114, 133–134, 167–168 |
| `wallet-proxy/test_fastpay_v3_held_effect_delivery.js` | 4–5, 61, 63, 69, 86–88, 92, 94–95, 107–108, 119, 122, 128 |
| `wallet-proxy/test_owned_objects_fleet_agreement.js` | 28, 50, 72, 162, 175–176, 197–200, 202–203, 210, 214, 217, 223–225, 234 |
| `wallet-proxy/test_proposer_routing.js` | 772, 784, 892, 899, 913 |
| `wallet-proxy/test_public_auth_boundary_regression.js` | 223 |
| `wallet-proxy/test_wallet_feed_owned_completeness.js` | 64 |
| `wallet-proxy/test_wallet_feed_revision_notification.js` | 26 |
| `wallet-web/src/lib/rpc-client.js` | 688, 700 |
| `wallet-web/src/lib/rpc-client.test.js` | 300, 302, 308, 310, 315, 335 |

<details>
<summary>Additional code, fixture and configuration candidates (400 files, 2,934 lines)</summary>

The field name is shared with block certificates, other protocols and ordinary prose. These candidates include all remaining files except .md, .rst and .txt prose with no named FastPay or checkpoint symbol. The author report includes the complete lexical index, including those 277 prose-only paths (1,088 lines).

| Path | Matching lines |
|---|---|
| `benchmarks/ai-governance/identity-packet-replay-20260903/inputs/requests.json` | 1 |
| `benchmarks/ai-governance/institution-reputation-packets-20260903/inputs/requests.json` | 1 |
| `benchmarks/ai-governance/institution-reputation-packets-20260903/outputs/correlation.json` | 1 |
| `benchmarks/ai-governance/institution-reputation-packets-20260904/inputs/requests.json` | 1 |
| `benchmarks/ai-governance/institution-reputation-unl-20260901/sources/xrpl-validator-metadata.json` | 1 |
| `benchmarks/ai-governance/reputation-h200-20260901/freeze_lookups.py` | 8 |
| `benchmarks/ai-governance/reputation-h200-20260901/package/inputs/lookup_snapshots.json` | 1 |
| `benchmarks/ai-governance/reputation-h200-20260901/package_v3/inputs/lookup_snapshots.json` | 1 |
| `benchmarks/ai-governance/reputation-h200-20260901/package_v4/inputs/lookup_snapshots.json` | 1 |
| `benchmarks/ai-governance/validator-identity-packets-20260901/index.json` | 1 |
| `benchmarks/ai-governance/validator-identity-packets-20260901/logs/postfiat/nHUdwzTWTQJzebbxcanZG2ERXikMLU9aAZa8cHtxosfiKq5N7Vd5.jsonl` | 20 |
| `benchmarks/ai-governance/validator-identity-packets-20260901/logs/xrpl/nHUHeq3QdVyLTUENPHAAJ1d5M1SbvY49rajs31mJS8CEfrvTfjn3.jsonl` | 35 |
| `benchmarks/ai-governance/validator-identity-packets-20260904/logs/xrpl/nHUr8EhgKeTc9ESNt4nMYzWC2Pu7GgRHMRTsNEyGBTCfnHPxmXcm.jsonl` | 21 |
| `benchmarks/cobalt-activate-or-retire/run_consensus_v2_cobalt_integration.py` | 747, 782, 799 |
| `benchmarks/cobalt-activate-or-retire/test_consensus_v2_cobalt_integration.py` | 46 |
| `benchmarks/cobalt-adversarial-verification/e2/campaign-manifest.json` | 12 |
| `benchmarks/cobalt-adversarial-verification/e4/clean-rerun/consensus-v2-cobalt-integration.json` | 60, 66, 114, 120, 168, 174, 222, 228, 276, 282, 330, 336, 384, 390, 438, 444, 492, 498, 546, 552, 600, 606, 654, 660, 708, 714, 762, 768, 816, 822, 870, 876, 924, 930, 978, 984, 1032, 1038, 1086, 1092, 1140, 1146, 1194, 1200, 1248, 1254, 1302, 1308, 1356, 1362, 1410, 1416, 1464, 1470, 1518, 1524, 1572, 1578, 1626, 1632, 1680, 1686, 1734, 1740, 1788, 1794, 1842, 1848, 1896, 1902, 1950, 1956, 2004, 2010, 2058, 2064, 2112, 2118, 2166, 2172, 2220, 2226, 2274, 2280, 2328, 2334, 2382, 2388, 2436, 2442, 2490, 2496, 2544, 2550, 2898, 2904, 2936, 2942, 2974, 2980, 3012, 3018, 3050, 3056, 3088, 3094, 3126, 3132, 3164, 3170, 3202, 3208, 3240, 3246, 3278, 3284, 3316, 3322, 3354, 3360, 3392, 3398, 3430, 3436, 3468, 3474, 3506, 3512, 3544, 3550, 3582, 3588, 3620, 3626, 3658, 3664, 3696, 3702, 3734, 3740, 3772, 3778, 3810, 3816, 3848, 3854, 3886, 3892, 3924, 3930, 3962, 3968, 4000, 4006, 4038, 4044, 4076, 4082, 4114, 4120, 4152, 4158, 4190, 4196, 4228, 4234, 4266, 4272, 4304, 4310, 4342, 4348, 4380, 4386, 4418, 4424, 4456, 4462, 4494, 4500, 4532, 4538, 4570, 4576, 4608, 4614, 4646, 4652 |
| `benchmarks/cobalt-adversarial-verification/e5/h924-block-certificate.json` | 11 |
| `benchmarks/cobalt-adversarial-verification/e5/source-pins.json` | 52 |
| `benchmarks/cobalt-adversarial-verification/e5/verify_packet.py` | 92, 133, 269–273, 400–401 |
| `benchmarks/cobalt-adversarial-verification/package_e5_packet.py` | 34–35, 105 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v2/SHA256SUMS` | 5 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v2/verifier.json` | 29 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v3/SHA256SUMS` | 12 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v3/verifier.json` | 29 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v4/SHA256SUMS` | 8 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v4/verifier.json` | 29 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v5/SHA256SUMS` | 10 |
| `benchmarks/cobalt-handoff-rehearsal/packet-authoritative-v5/verifier.json` | 29 |
| `benchmarks/cobalt-handoff-rehearsal/packet-release-qualified-v1/SHA256SUMS` | 6 |
| `benchmarks/cobalt-handoff-rehearsal/packet-release-qualified-v1/verifier.json` | 29 |
| `benchmarks/cobalt-handoff-rehearsal/run_rehearsal.py` | 500, 520 |
| `benchmarks/cobalt-rippled-liveness/packet/cobalt-report.json` | 1284, 2522, 2654, 2811, 2973, 3135, 4677, 6033, 6191, 6359, 6552, 6745, 8379, 8555, 10081, 10257, 10498, 10784, 11095, 11381, 13918, 14369, 16881, 17167, 17618, 18339, 19250, 20271, 21317 |
| `benchmarks/cobalt-rippled-liveness/packet/kpi-report.json` | 64, 80, 96, 112, 128, 144, 192, 208, 224, 240, 256, 272, 320, 336, 352, 368, 384, 400, 416, 432, 480, 496, 512, 528, 544, 560, 576, 592, 608 |
| `benchmarks/storage-scaling/run_migration_rehearsal.py` | 353, 612, 721–724, 726, 728, 739, 768, 1564, 1581, 1591, 1624–1625 |
| `benchmarks/storage-scaling/run_paired_campaign.py` | 3220 |
| `big_milestone/feedback/round-1/raw/02-message-protocol--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-1/raw/03-validator-program--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-1/raw/08-onchain-identity--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-2/raw/02-message-protocol--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-2/raw/03-validator-program--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-3/raw/02-message-protocol--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-4/raw/03-validator-program--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-4/raw/08-onchain-identity--claude-opus-5.5.json` | 4 |
| `big_milestone/feedback/round-4/scores.json` | 301 |
| `crates/arc-conformance/fixtures/arc-block-a.json` | 10 |
| `crates/arc-conformance/fixtures/arc-block-b.json` | 10 |
| `crates/arc-conformance/src/bin/capture.rs` | 100, 159, 177 |
| `crates/arc-conformance/src/lib.rs` | 25, 86, 88, 90, 126–127, 131, 134, 140, 173, 202–203, 226, 231, 316, 333–334, 362 |
| `crates/bench_harness/src/main.rs` | 189, 202, 208 |
| `crates/bridge/src/ethereum_checkpoint.rs` | 25, 31–32, 39, 42, 161, 164, 166–167, 175, 184, 191 |
| `crates/cobalt_e1_harness/src/main.rs` | 336, 350 |
| `crates/consensus_cobalt/examples/cobalt_stale_replay.rs` | 353, 359, 365, 371, 377 |
| `crates/consensus_cobalt/src/dabc_registry.rs` | 1668 |
| `crates/consensus_cobalt/src/internal_validation.rs` | 144, 156, 159, 162, 165, 179, 190, 194, 245, 410, 441, 480, 482–483, 485–486, 488, 498, 502–503, 1427, 1637 |
| `crates/consensus_cobalt/src/tests.rs` | 1236, 1246, 1274, 1283, 1298, 1324, 1344, 1353, 1360, 1369, 1392, 1420, 3437, 3454–3460, 3473, 3491, 3494, 3499, 3508, 3636, 3638, 3640 |
| `crates/consensus_cobalt/src/trust_graph_governance.rs` | 1112, 1118, 1130, 1140, 1241, 1257, 1306, 1311, 1327, 1333, 1336, 1344, 1349–1351, 1353, 1355–1356, 1358–1359, 1361–1362, 1364–1365, 1367, 1369–1371, 1373–1375, 1377, 1380–1382, 1384–1387, 1394, 1401–1410 |
| `crates/consensus_cobalt/src/validator_admission_policy.rs` | 507 |
| `crates/crypto_provider/examples/ml_dsa_budget.rs` | 19 |
| `crates/crypto_provider/src/lib.rs` | 29, 353 |
| `crates/ethereum-contracts/src/ThresholdMintSettlementVerifier.sol` | 6, 8, 147, 151–152, 156, 159–164, 167, 188–189, 193–198, 204–208, 224–225, 228, 241–242, 245, 248, 251, 254, 257, 260–264 |
| `crates/ethereum-contracts/test/PFTLUniswapOfficialFork.t.sol` | 61, 75, 81, 83, 85 |
| `crates/ethereum-contracts/test/ThresholdMintSettlementVerifier.t.sol` | 65–67, 90, 95–96, 99, 106, 108, 110–111, 113, 115, 129–130, 135, 140, 147, 153–156, 171–172, 310, 324, 330 |
| `crates/execution/src/external_lane_release.rs` | 220 |
| `crates/execution/src/fastswap.rs` | 83 |
| `crates/execution/src/fastswap_bridge.rs` | 211, 216, 219–220, 224–225, 229, 1103, 1107–1108, 1114, 1122 |
| `crates/execution/src/fastswap_checkpoint.rs` | 155, 160, 163, 166–167, 192, 194, 205, 216, 279, 304, 457, 460, 471, 474, 480, 490, 495, 502, 516, 521 |
| `crates/execution/src/fastswap_control.rs` | 101, 106, 109, 112, 116, 139, 144, 149, 157, 162, 173, 175, 426–427, 546, 549, 553, 561, 569, 746 |
| `crates/execution/src/fastswap_decision.rs` | 54, 57–58, 61, 67, 100, 183, 186–187, 190, 194, 210, 216, 345, 347, 375, 377, 482, 523, 530–531, 535, 541, 544, 558, 575, 584, 593, 659–660, 671, 678, 684, 690, 701, 707 |
| `crates/execution/src/market_nav_execution_tests.rs` | 4324, 4341, 4699 |
| `crates/execution/src/owned_transfer.rs` | 5, 258, 303, 411, 473, 1660 |
| `crates/execution/src/pftl_uniswap_ethereum_verification.rs` | 363 |
| `crates/execution/src/signer_committee_rotation_dry_run_tests.rs` | 62, 64, 156, 261, 351 |
| `crates/execution/src/solana_bridge.rs` | 131, 135 |
| `crates/execution/src/train_a_regression_tests.rs` | 1166, 1388 |
| `crates/fastpay-prototype/src/cancellation_model.rs` | 5–6, 10, 12, 14, 21, 247, 251, 259, 261, 266, 270, 278–279, 295, 299–300, 305, 310, 318, 320, 322, 326, 333, 338, 357, 378, 381, 384, 390–392, 410–411, 414–415, 418, 421, 425, 429, 520, 569, 572, 616, 630, 637, 657, 665, 678, 683, 688, 699, 734, 737, 739, 745, 749, 765, 789–790, 793, 796 |
| `crates/fastpay-prototype/src/flow.rs` | 2, 4, 82, 93, 109 |
| `crates/fastpay-prototype/src/lib.rs` | 5, 14, 88, 100, 167, 183, 186, 196, 346, 354 |
| `crates/fastpay-prototype/src/main.rs` | 107 |
| `crates/fastpay-prototype/src/state.rs` | 86, 419, 423 |
| `crates/fastswap_model/src/lib.rs` | 357, 548–549 |
| `crates/fuzz_harness/src/main.rs` | 373, 376 |
| `crates/node/src/bin/fastswap_bootstrap_payload.rs` | 126, 130 |
| `crates/node/src/bin/fastswap_wallet_payload.rs` | 73 |
| `crates/node/src/bin/postfiat_cobalt_liveness_simulation.rs` | 683, 688, 692, 694–695, 700, 703, 786, 790, 794, 810 |
| `crates/node/src/bin/postfiat_cobalt_shadow.rs` | 157 |
| `crates/node/src/block_clock.rs` | 5, 15, 17, 89, 555, 557, 563–564, 566, 573, 584–585, 668, 724, 733–734, 737, 774, 789, 1132, 1146, 1149, 1195, 1199, 1259, 1275 |
| `crates/node/src/block_format_golden_tests.rs` | 4–5, 61, 139, 141, 144, 230, 273, 315, 351, 353–354 |
| `crates/node/src/block_vote_records.rs` | 12 |
| `crates/node/src/certified_delivery_quorum.rs` | 17 |
| `crates/node/src/certified_send_completed_index.rs` | 1735, 1754, 1756, 1759, 1781, 1820, 1824–1825, 1827, 1835, 1839 |
| `crates/node/src/cobalt_authority_certificate.rs` | 63, 153, 339, 342, 344–347, 350, 355, 410, 418, 435, 445, 486, 497, 499, 502, 505, 511–512, 540, 822, 881, 883, 888, 890, 910, 913, 917, 923, 927, 929, 931, 933, 939, 943, 960, 962, 964 |
| `crates/node/src/cobalt_handoff.rs` | 476, 490, 600, 1140, 1357, 1438, 1475, 1479, 1482, 1484, 1486, 1488, 1501, 1504, 1506, 1523–1524, 1527, 1529, 1534, 1946, 1987, 1993, 2016, 2025, 2042, 2045, 2047, 2050, 2166, 2168, 2173, 2244, 2253–2255, 2260, 2263, 2274, 2280 |
| `crates/node/src/cobalt_handoff_rehearsal.rs` | 944, 949, 952, 957–958, 966–967, 975, 977–978, 984, 1014, 1017–1019, 1021, 1034, 1042, 1057, 1085, 1329–1332, 1390, 1396, 1399, 1405, 1472, 1478, 1485 |
| `crates/node/src/cobalt_shadow.rs` | 1189, 1225, 2223 |
| `crates/node/src/cobalt_shadow_tests.rs` | 788 |
| `crates/node/src/consensus_v2_store.rs` | 93, 297, 300, 308–309, 311, 313–314, 324, 326, 331, 351, 368, 375–377, 380, 384, 392, 399, 401, 405, 408, 410, 414, 421–422, 427, 430, 443, 448, 460–461, 476–477, 490, 496–497, 539, 546, 552, 554, 559, 569, 576, 578, 582, 586, 596, 601, 603–604, 613, 628–630, 674, 682–683, 686, 690, 696, 1439, 1448, 1450, 1561, 1570, 1573, 1654 |
| `crates/node/src/ethereum_checkpoint_signing.rs` | 358–361, 1312–1313, 1322–1323, 1326, 2267–2268, 2276, 2278 |
| `crates/node/src/external_lane_checkpoint_source.rs` | 5, 604, 668–669, 675–676, 680, 687, 689, 691, 693, 820 |
| `crates/node/src/fastswap_committee_migration.rs` | 182, 403, 424, 427–429, 432, 436 |
| `crates/node/src/fastswap_committee_migration_tests.rs` | 153–154, 194, 205, 464, 469–470 |
| `crates/node/src/fastswap_control_signing.rs` | 5, 193–194, 546, 550, 553–555, 653–654, 658, 737, 780–781, 784, 793, 796, 806, 820, 823, 864, 925, 927–928, 970, 1054–1055, 1060, 1102, 1144 |
| `crates/node/src/fastswap_service.rs` | 346–347, 352, 357, 440, 753, 1050, 1170, 1301, 1368, 1412, 1855–1857, 1859, 1861, 2011, 3193, 3196, 3303, 3306, 4287, 4292, 4294 |
| `crates/node/src/finality_view_recovery.rs` | 195, 212 |
| `crates/node/src/governance_agent_parts/implementation_guarded_apply.rs` | 305, 331, 677 |
| `crates/node/src/main_parts/cli_dispatch_parts/group_01.rs` | 415, 542, 601, 672, 750, 864 |
| `crates/node/src/main_parts/cli_dispatch_parts/group_03.rs` | 1842, 1865, 2709, 2719–2720, 2728, 2731–2732, 2791, 2799–2800, 2806–2807, 2824, 2971–2972, 2984 |
| `crates/node/src/main_parts/cli_dispatch_parts/group_04.rs` | 33, 416, 445, 471, 1344, 2004, 2138, 2285, 2290, 2304, 2306, 2316–2318, 2322, 2329, 2331, 2339–2341, 2485, 2501, 2503, 2511–2513, 2521, 2523, 2530, 2546, 2562 |
| `crates/node/src/main_parts/runtime_helpers.rs` | 683, 688–692, 780–781, 840, 845–848, 858, 866, 878–880, 906, 949, 954–955, 957–959, 1009, 1023 |
| `crates/node/src/main_parts/tests/block_clock_late_vote_tests.rs` | 3, 183, 341, 345, 363, 444, 489, 504 |
| `crates/node/src/main_parts/tests/pq_payment_local_chain_tests.rs` | 497, 668, 869, 942 |
| `crates/node/src/main_parts/tests/pq_payment_rehearsal_tests.rs` | 189 |
| `crates/node/src/main_parts/tests/private_action_six_validator_tests.rs` | 36, 860–861, 864, 869 |
| `crates/node/src/main_parts/tests/quorum_delivery_six_validator_tests.rs` | 452, 477, 486, 638, 654, 1061, 1064, 1365 |
| `crates/node/src/main_parts/tests/transport_batch_payload_tests.rs` | 1388–1390, 1392, 1401, 1464, 1468, 1484–1485, 1489, 1496, 1507, 1509, 1514, 1573, 1605, 1628, 1836, 2276, 2278, 2280, 2318–2319, 2326, 2845–2846, 2848–2849, 3455, 3539, 3589, 3627, 3712, 3764, 3816, 3872, 3920, 4005, 4155, 4162, 4194, 4241, 4245–4246, 4252, 4274, 4312, 4330, 4403, 4433, 4454, 4476–4477, 4544–4545, 4551, 4645, 4667, 4672–4673, 4689, 4692, 4694, 4700, 4720, 4725–4726, 4728–4729, 4748, 4754, 4762–4766, 4772, 4781–4782, 4787, 4794, 4813, 4839, 4870, 4872, 4883, 4916, 4934, 4968, 5074, 5106, 5115, 5141–5143, 5145–5147, 5458, 5756, 5795, 6140, 6155, 6160 |
| `crates/node/src/orchard_state_application.rs` | 1695 |
| `crates/node/src/pftl_swap_service.rs` | 1184, 2019, 2145, 2152, 2179, 2196 |
| `crates/node/src/release_upgrade.rs` | 458 |
| `crates/node/src/solana_exit_release_height_fastlane_cases.rs` | 34 |
| `crates/node/src/tests/a666_recovery_regression_tests.rs` | 49, 62, 83, 215–218, 221, 246–247, 250, 358–361, 364 |
| `crates/node/src/tests/asset_orchard_pricing_enforcement_tests.rs` | 11 |
| `crates/node/src/tests/external_lane_checkpoint_source_tests.rs` | 378, 423, 599, 602, 604, 608, 638–639, 643–644, 680, 690, 735–736, 746–747, 879–880, 893–894, 899–900, 902, 904, 906–907, 921, 931, 947, 949, 958, 1057–1058, 1081, 1121 |
| `crates/node/src/tests/external_lane_export_proof_tests.rs` | 271 |
| `crates/node/src/tests/external_lane_local_evm_tests.rs` | 54, 56, 62 |
| `crates/node/src/tests/external_lane_roundtrip_tests.rs` | 190, 195, 207 |
| `crates/node/src/tests/governance_amendment_replay_tests.rs` | 780 |
| `crates/node/src/tests/pq_payment_accounting.rs` | 757, 762 |
| `crates/node/src/tests/private_action_admission_tests.rs` | 468, 471 |
| `crates/node/src/tests/private_pool_receipt_market_tests.rs` | 31 |
| `crates/node/src/tests/recipient_format_activation.rs` | 13 |
| `crates/node/src/tests/rejected_fee_require_memo.rs` | 17 |
| `crates/node/src/tests/validator_registry_continuation_tests.rs` | 680–681, 683, 835–836, 840, 928, 944, 1029 |
| `crates/node/src/tests/vault_bridge_governed_route.rs` | 45, 1309, 3204, 3222, 3258, 3324, 3343 |
| `crates/node/src/tests/yolo_target_receipt_tests.rs` | 249, 257, 272, 384 |
| `crates/node/src/transport_cli.rs` | 29, 1295–1296, 1744, 1746, 1768, 1869, 1880, 1888, 1975, 2005, 2010, 2166, 2191, 2199, 2210, 2394, 2526, 3685, 4198, 4200–4202, 4209, 4219, 4223, 4248, 4251, 4257, 4324, 4327, 4392 |
| `crates/node/src/validator_catch_up.rs` | 10, 15 |
| `crates/node/src/validator_loop.rs` | 22–23, 106, 409–410, 605, 612, 1497, 1501, 1853, 1980–1981, 1984, 1988, 1994–1995, 1998–2000, 2003–2004, 2009–2010, 2074, 2110, 2119, 2121, 2158, 2162, 2165–2166, 2178–2179, 2188, 2198, 2267, 2270, 2275, 2383–2384, 2387 |
| `crates/node/src/validator_signer.rs` | 115, 1828 |
| `crates/node/src/validator_uptime.rs` | 189 |
| `crates/node/src/vault_bridge_conservation.rs` | 1221 |
| `crates/node/testdata/fastswap-bootstrap-current-epoch/activate-committee.json` | 1 |
| `crates/node/testdata/pfeth-reserve-replay/block-962.json` | 14 |
| `crates/node/testdata/pfeth-reserve-replay/block-967.json` | 14 |
| `crates/node/testdata/wan-devnet-catchup-block-3/block-certificate.json` | 12 |
| `crates/node/testdata/wan-devnet-catchup-block-3/block.json` | 12 |
| `crates/node/testdata/wan-devnet-height-2-seed/blocks.append.jsonl` | 1–2 |
| `crates/node/tests/atomic_swap_local_six.rs` | 368, 470, 472, 474–475, 480–481, 485, 526, 621, 623, 625–626, 631–632, 635 |
| `crates/node/tests/fixtures/fastswap-committee-migration/7.1-anchor-checkpoint.fastlane-primary.json` | 1 |
| `crates/node/tests/fixtures/fastswap-committee-migration/7.2-activate-committee.fastlane-primary.json` | 1 |
| `crates/node/tests/fixtures/private-actions-v1/schema.json` | 707 |
| `crates/node/tests/large_validator_chains.rs` | 132 |
| `crates/node/tests/local_chain/mod.rs` | 167 |
| `crates/node/tests/validator_signer_process.rs` | 270, 612 |
| `crates/ordering_fast/src/consensus_v2.rs` | 123, 125–126, 129, 131, 146, 155, 160, 162, 165, 484, 541, 557, 566–570, 637, 648–650, 656, 659, 664–666, 672, 674–676, 689, 696, 698, 703–705, 747, 758, 762, 766, 783–784, 803, 807, 812, 817–819, 825, 827, 841, 843–844, 849, 1054, 1056–1057, 1062, 1079, 1088–1092, 1098, 1244, 1331–1332, 1336–1341, 1344–1346, 1353, 1355, 1359–1364, 1367–1369, 1520, 1523, 1532, 1538, 1545 |
| `crates/ordering_fast/src/consensus_v2/tests.rs` | 69, 481, 490–491, 644, 763 |
| `crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs` | 149, 195, 257, 282, 286 |
| `crates/ordering_fast/src/consensus_v2/tests/timeout_qc_merge.rs` | 192, 407, 421, 428–429, 436, 453, 459, 468, 475, 526, 618, 654, 685, 695–696 |
| `crates/ordering_fast/src/lib.rs` | 430, 468, 473–476, 478, 480, 483–484, 486, 490–493, 497, 502, 504, 509–511, 514, 516–517, 525, 530–533, 535, 537, 540–541, 546–548, 552, 557, 559, 562–564, 568–570, 573, 575–576, 1663, 2614, 2621, 2629, 2637–2641, 2643, 2646, 2715–2719, 2750, 2758–2759, 2762 |
| `crates/pftl_uniswap_proofs/src/tests.rs` | 495–496 |
| `crates/pfusdc_proofs/src/lib.rs` | 229, 482, 484, 486 |
| `crates/rpc_sdk/src/bin/fastswap_wallet_service.rs` | 474–475, 861 |
| `crates/rpc_sdk/src/fastswap_client.rs` | 282, 669, 715, 723, 731, 735, 740, 743, 750, 775, 794, 1050–1051, 1053, 1056, 1062, 1065, 1236, 1239 |
| `crates/rpc_sdk/src/fastswap_session.rs` | 337, 339, 352 |
| `crates/rpc_sdk/src/fastswap_wallet.rs` | 137, 141, 143, 188, 191, 193, 235, 238, 240 |
| `crates/rpc_sdk/src/fastswap_wire.rs` | 10 |
| `crates/rpc_sdk/src/owned_recovery_capabilities_tests.rs` | 101 |
| `crates/rpc_sdk/src/protocol_request_tests.rs` | 132, 146, 153, 155, 165, 167, 318, 321, 337, 340, 4010, 4038, 4073, 4183 |
| `crates/rpc_sdk/src/response_validation_tests.rs` | 210, 977, 2786, 2800, 2945, 2990, 3020, 3046, 3072, 3088, 3103, 3131, 3159, 3185, 3225, 3276, 3319, 3370, 3421, 3435, 5539 |
| `crates/rpc_sdk/src/wallet_sdk.rs` | 1310, 1312–1313, 1317, 1319–1320, 1437, 1449, 1454, 1460, 1469, 1474, 1487 |
| `crates/rpc_sdk/tests/cli_validate_response_request_file.rs` | 173 |
| `crates/rpc_sdk/tests/fixtures/final-checkpoint-epoch1.fastlane-primary.json` | 1 |
| `crates/storage/src/fastswap_store.rs` | 965, 967–968, 970, 982 |
| `crates/types/src/account_owned_asset_types.rs` | 50, 53, 66, 91, 396, 417 |
| `crates/types/src/block_clock_types.rs` | 12, 63 |
| `crates/types/src/compact_vote.rs` | 5, 8, 25, 89, 99 |
| `crates/types/src/compact_vote/tests.rs` | 440, 485 |
| `crates/types/src/consensus_v2_types.rs` | 28, 101, 151, 158 |
| `crates/types/src/pfusdc_arc_type_tests.rs` | 30 |
| `crates/types/src/private_actions_v1.rs` | 149–150 |
| `crates/types/src/solana_bridge.rs` | 215 |
| `crates/wallet_wasm/src/lib.rs` | 714–716, 722–724 |
| `deployments/a666-mainnet-20260727/01-asset-create/finality.responses.json` | 46 |
| `deployments/a666-mainnet-20260727/02-nav-profile-register/finality.responses.json` | 66 |
| `deployments/a666-mainnet-20260727/03-nav-asset-register/finality.responses.json` | 86 |
| `deployments/a666-mainnet-20260727/04-opening-holder-trust/finality.responses.json` | 106 |
| `deployments/a666-mainnet-20260727/05-opening-holder-authorize/finality.responses.json` | 126 |
| `deployments/a666-mainnet-20260727/06b-opening-reserve-submit/finality.responses.json` | 26 |
| `deployments/a666-mainnet-20260727/07-opening-epoch-finalize/finality.responses.json` | 46 |
| `deployments/a666-mainnet-20260727/08-opening-nav-mint/finality.responses.json` | 66 |
| `deployments/a666-mainnet-20260727/09-production-route-init/finality.responses.json` | 86 |
| `deployments/a666-mainnet-20260727/10-production-route-activate/finality.responses.json` | 106 |
| `deployments/a666-mainnet-20260727/11a-nav-valuation-unit-fix/finality.responses.json` | 126 |
| `deployments/a666-mainnet-20260727/11b-opening-inventory-export/finality.responses.json` | 26 |
| `deployments/a666-mainnet-20260727/13-opening-export-proof/checkpoint-witness.json` | 22, 596, 1170, 1744 |
| `deployments/a666-mainnet-20260727/13-opening-export-proof/receipt-witness.json` | 22, 596, 1170, 1744 |
| `deployments/combined-fastpay-20260925/observed/after-validator-0.json` | 299, 646, 992, 1338, 1684, 2030 |
| `deployments/combined-fastpay-20260925/observed/after-validator-1-apply.json` | 297, 644, 990, 1336, 1682, 2028 |
| `deployments/combined-fastpay-20260925/observed/after-validator-1.json` | 297, 644, 990, 1336, 1682, 2028 |
| `deployments/combined-fastpay-20260925/observed/after-validator-2.json` | 300, 647, 994, 1340, 1686, 2032 |
| `deployments/combined-fastpay-20260925/observed/after-validator-3.json` | 301, 648, 995, 1342, 1688, 2034 |
| `deployments/combined-fastpay-20260925/observed/after-validator-4.json` | 302, 649, 996, 1343, 1690, 2036 |
| `deployments/combined-fastpay-20260925/observed/after.json` | 303, 650, 997, 1344, 1691, 2038 |
| `deployments/combined-fastpay-20260925/observed/before.json` | 295, 641, 987, 1333, 1679, 2025 |
| `deployments/combined-fastpay-20260925/observed/resume-before.json` | 295, 641, 987, 1333, 1679, 2025 |
| `deployments/combined-fastpay-20260928/observed/after-validator-0.json` | 299, 646, 993, 1340, 1687, 2034 |
| `deployments/combined-fastpay-20260928/observed/after-validator-1-apply.json` | 298, 645, 992, 1339, 1686, 2033 |
| `deployments/combined-fastpay-20260928/observed/after-validator-1.json` | 298, 645, 992, 1339, 1686, 2033 |
| `deployments/combined-fastpay-20260928/observed/after-validator-2.json` | 300, 647, 994, 1341, 1688, 2035 |
| `deployments/combined-fastpay-20260928/observed/after-validator-3.json` | 301, 648, 995, 1342, 1689, 2036 |
| `deployments/combined-fastpay-20260928/observed/after-validator-4.json` | 302, 649, 996, 1343, 1690, 2037 |
| `deployments/combined-fastpay-20260928/observed/after-validator-5.json` | 303, 650, 997, 1344, 1691, 2038 |
| `deployments/combined-fastpay-20260928/observed/after.json` | 303, 650, 997, 1344, 1691, 2038 |
| `deployments/combined-fastpay-20260928/observed/before.json` | 296, 643, 990, 1337, 1684, 2031 |
| `deployments/combined-release-20260915/logs/candidate-checkpoint-import-1020.stderr` | 40, 43–47, 130–131, 154, 162, 174–176, 197, 231, 236–237, 239–241, 290, 304 |
| `deployments/combined-release-20260915/logs/candidate-verify-blocks-1020.stderr` | 29, 32–36, 119–120, 143, 151, 163–165, 186, 220, 225–226, 228–230, 279, 293 |
| `deployments/combined-release-20260915/logs/final-candidate-verify-state-1020.stderr` | 29, 32–36, 119–120, 143, 151, 163–165, 186, 220, 225–226, 228–230, 279, 293 |
| `deployments/combined-release-20260915/logs/rollback-restored-verify-state-0.stderr` | 29, 32–36, 118–119, 142, 150, 162–164, 185, 219, 224–225, 227–229, 278, 292 |
| `deployments/combined-release-20260915/logs/snapshot-export-1020.stderr` | 29, 32–36, 118–119, 142, 150, 162–164, 185, 219, 224–225, 227–229, 278, 292 |
| `deployments/combined-release-20260915/logs/wallet-web-test.log` | 1286–1287, 1304–1305, 1340–1341 |
| `deployments/registry-fix-20260831/deploy-receipt.json` | 35 |
| `deployments/release-repair-20260925/canary-backup-1036/logs/merged-import-tampered-signature.stderr` | 29, 32–36, 119–120, 143, 151, 163–165, 186, 220, 225–226, 228–230, 279, 293 |
| `deployments/release-repair-20260925/canary-backup-1036/logs/merged-import-wrong-key.stderr` | 29, 32–36, 119–120, 143, 151, 163–165, 186, 220, 225–226, 228–230, 279, 293 |
| `deployments/release-repair-20260925/history-run.json` | 295 |
| `deployments/release-repair-20260925/history/r4-full-replay-probe-validator-0.stderr.log` | 29, 32–36, 118–119, 142, 150, 162–164, 185, 219, 224–225, 227–229, 278, 292 |
| `deployments/release-repair-20260925/logs/r4-full-replay-probe-validator-0.stderr` | 29, 32–36, 118–119, 142, 150, 162–164, 185, 219, 224–225, 227–229, 278, 292 |
| `deployments/release-repair-20260925/receipts/r4-full-replay-probe-validator-0.json` | 33 |
| `deployments/release-repair-20260925/receipts/timeout-votes-lib.json` | 41 |
| `deployments/release-repair-20260925/receipts/view-recovery-bin.json` | 44 |
| `deployments/release-repair-20260925/software-gates.json` | 142, 192 |
| `deployments/release-repair-20260928/canary-backup/logs/canary-import-tampered-signature.stderr` | 29, 32–36, 119–120, 143, 151, 163–165, 186, 220, 225–226, 228–230, 279, 293 |
| `deployments/release-repair-20260928/logs/build-driver.log` | 5 |
| `deployments/release-repair-20260928/logs/interrupted-build-driver-first.log` | 2 |
| `deployments/release-repair-20260928/receipts/timeout-votes-lib.json` | 41 |
| `deployments/release-repair-20260928/receipts/view-recovery-bin.json` | 44 |
| `deployments/release-repair-20260928/software-gates.json` | 95, 146 |
| `deployments/release-repair-20260928/tools/readme.py` | 45 |
| `deployments/release-repair-20260928/tools/software.py` | 29–30 |
| `docker-compose.wallet-public.yml` | 82, 101 |
| `docs/assets/evidence/ai-residual-review-lift-sim-report.json` | 912, 1962, 3012 |
| `docs/assets/evidence/model-candidate-bakeoff-v2-adversarial-packets.json` | 1315, 1325, 1458 |
| `docs/business/pfusdc-on-arc-round-trip-20260902.html` | 147, 172–173, 175, 237, 266 |
| `docs/evidence/a666-public-reserve-product-20260803/regressions/regression-manifest.json` | 624, 650 |
| `docs/evidence/arc-mvp-20260828/conformance-test.log` | 15 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/arc-profile-register-round.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-932.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-934.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-935.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-936.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-937.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-938.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-939.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/devnet/live-940.finality.json` | 12 |
| `docs/evidence/arc-mvp-20260828/devnet-20260902/egress/egress-witness.json` | 23, 597, 1171, 1745, 2319, 2893, 3467, 4041, 4615, 5229, 5843, 6417, 6991, 7565, 8179, 8753, 9361 |
| `docs/governance/agent/fixtures/dry_run_model_request.json` | 494 |
| `docs/governance/agent/fixtures/performance_methodology_policy/valid_performance_methodology_policy.json` | 25, 28, 67 |
| `docs/governance/agent/fixtures/verifiable_constitution/initial_context_packet.json` | 232, 236 |
| `docs/governance/agent/fixtures/verifiable_constitution/non_validator_rebuttal_packet.json` | 44, 47 |
| `docs/governance/agent/fixtures/verifiable_constitution/pq_authorization_constitutional_decision_packet.json` | 40 |
| `docs/governance/agent/fixtures/verifiable_constitution/pq_authorization_constitutional_question.json` | 9–10, 64, 77–79, 81 |
| `docs/review/base-lock-rehearsal-20261105/manifest.json` | 31 |
| `docs/review/base-sepolia-lock-rehearsal-20261106/part-2.json` | 55, 63–64, 89, 127, 145 |
| `docs/review/lane-roundtrip-rehearsal-20261110/manifest.json` | 361 |
| `docs/status/A666-SCORE-ARTIFACT-HASH-MANIFEST-20260808.json` | 387, 392, 397 |
| `docs/status/OPEN-SOURCE-PROOF-PUBLIC-INPUT-INVENTORY-20260716.json` | 1095, 1100, 1282, 1287, 1391, 1396, 1578, 1583 |
| `docs/status/ambient-finding-disposition-ledger/p1-601-677.json` | 367 |
| `docs/yolo/evidence/target-receipt-v1-closed-market-mu-20260906-summary.json` | 5 |
| `docs/yolo/evidence/target-receipt-v1-closed-market-nvda-20260906-summary.json` | 5 |
| `docs/yolo/evidence/target-receipt-v1-liquid-mu-20260906-summary.json` | 5 |
| `docs/yolo/evidence/target-receipt-v1-liquid-nvda-20260906-summary.json` | 5 |
| `formal/lean/consensus-v2/ConsensusV2/BugHunt.lean` | 34, 38, 214 |
| `formal/lean/consensus-v2/ConsensusV2/Safety.lean` | 575 |
| `formal/lean/consensus-v2/ConsensusV2/StateMachine.lean` | 67, 114, 153, 190, 229, 238, 516 |
| `formal/lean/consensus-v2/ConsensusV2/TimeoutQc.lean` | 5, 15, 101, 387, 694, 715, 726 |
| `formal/lean/consensus-v2/ConsensusV2/Types.lean` | 5 |
| `formal/lean/consensus-v2/ConsensusV2/ViewChangeLiveness.lean` | 14, 26, 30–31, 181, 340, 363, 365, 428, 431 |
| `ops/b23/submit_transfer.py` | 5 |
| `ops/b24-live/clear_launch_stall.py` | 6 |
| `ops/b24-live/launch_ack.py` | 56–57 |
| `ops/b24-live/phase6_ack.py` | 55–56 |
| `ops/b24-live/phase6_funding.py` | 38 |
| `ops/b24-live/phase6_report.py` | 22 |
| `ops/b24-live/repair_u4.py` | 65 |
| `ops/release6/compare-checkpoints.py` | 34, 51 |
| `ops/sol-live/exit_precheck.py` | 237, 265 |
| `ops/sol-live/exit_setup.py` | 453 |
| `ops/sol-live/govern.py` | 233 |
| `ops/sol-live/mainnet-capture.py` | 132 |
| `ops/sol-live/mainnet-go.py` | 134 |
| `ops/sol-live/mainnet-relay.py` | 21 |
| `ops/sol-live/observer-anchor.py` | 17 |
| `ops/sol-live/observer-receipt.py` | 15, 20–21, 39–40, 42, 59 |
| `ops/sol-live/profile.py` | 1 |
| `ops/sol-live/relay-service.py` | 127 |
| `ops/sol-recorder/ancestry/ops/sol-live/retain.py` | 10 |
| `ops/sol-recorder/ops/sol-live/profile.py` | 1 |
| `ops/sol-recorder/solana/deploy/recorder.py` | 72, 86 |
| `ops/sol-recorder/tools/pfusdc-sol-relay/source.py` | 199 |
| `ops/validator-rpc/postfiat-rpc-catchup@.service` | 14 |
| `programs/pftl-uniswap-receipt-v2/fixtures/delayed-update-after.json` | 22 |
| `programs/pftl-uniswap-receipt-v2/fixtures/delayed-update.json` | 23, 606 |
| `programs/pftl-uniswap-receipt-v2/fixtures/export.json` | 11, 202 |
| `programs/pftl-uniswap-receipt-v2/fixtures/gap-block.json` | 6 |
| `programs/pftl-uniswap-receipt-v2/fixtures/later-block.json` | 6 |
| `programs/pftl-uniswap-receipt-v2/fixtures/rotation-child.json` | 22 |
| `programs/pftl-uniswap-receipt-v2/fixtures/rotation.json` | 23, 606, 1228 |
| `programs/pfusdc-arc-ingress/src/lib.rs` | 802, 1018, 1045 |
| `programs/pfusdc-sol-ingress/src/certificate.rs` | 4, 7, 58, 64, 221, 223 |
| `programs/pfusdc-sol-ingress/src/handoff.rs` | 4, 19, 172, 179, 208–209, 224, 230, 265, 272, 278 |
| `programs/pfusdc-sol-ingress/src/lib.rs` | 13, 24, 359, 454, 475, 488, 505, 508, 515, 519, 525, 529–531, 536, 541, 544, 546, 550, 556, 559, 562 |
| `programs/pfusdc-sol-ingress/src/recorder.rs` | 2 |
| `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs` | 4, 7, 58, 64, 179, 181 |
| `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs` | 4, 19, 172, 179, 208–209, 224, 230, 265, 272, 278 |
| `programs/pfusdc-sol-mainnet-ingress/src/lib.rs` | 13, 25, 381, 454, 458, 482, 495, 506, 508, 515–516, 520, 524–525, 529, 534, 537–538, 540, 544, 552, 555–556 |
| `programs/pfusdc-sol-mainnet-ingress/src/recorder.rs` | 2 |
| `programs/pfusdc-sol-mainnet-ingress/src/shards.rs` | 5 |
| `proto/postfiat/message/v1/message.proto` | 240, 252, 292 |
| `python/postfiat_rpc/cobalt.py` | 1783 |
| `python/postfiat_rpc/external_lane_watcher.py` | 53, 611, 623, 631–632 |
| `python/postfiat_rpc/pq_browser.py` | 242, 249 |
| `python/postfiat_rpc/pq_wallet.py` | 83, 153 |
| `python/postfiat_rpc/proto/postfiat/message/v1/message.proto` | 240, 252, 292 |
| `python/postfiat_rpc/tasknode_unl_policy.py` | 432, 442, 467 |
| `python/postfiat_rpc/z3_cycle.py` | 464 |
| `python/tests/test_block_byte_account.py` | 49, 73, 79–80 |
| `python/tests/test_pfusdc_h314_residual_gate.py` | 145–146, 160, 170, 180, 189 |
| `python/tests/test_release_flow.py` | 103 |
| `python/tests/test_safe_rollout.py` | 92 |
| `python/tests/test_tasknode_unl_native_registry.py` | 19, 129 |
| `python/tests/test_validator_uptime_observer.py` | 523, 586, 606 |
| `python/tests/test_z3_cycle.py` | 101 |
| `scripts/a666-mainnet-record-destination-consume.sh` | 95, 129, 240, 244–247, 260, 277 |
| `scripts/a666-mainnet-return-import.sh` | 166, 170–173, 192, 216 |
| `scripts/a666-r4-return-artifact-stage` | 5, 37, 49, 76, 78, 83, 157, 160, 273, 314, 419, 434, 437–438, 441–442, 476, 620 |
| `scripts/block-byte-account-local` | 10, 135 |
| `scripts/check-a666-public-source-qualification` | 186–191, 197 |
| `scripts/check-nav-reserve-proof-fuzz-smoke` | 87 |
| `scripts/compact-vote-size-model` | 16, 79–82, 101, 113–114, 124, 132, 152, 202, 207 |
| `scripts/one-validator-off-local-check` | 13–14, 20, 217–218, 220, 222, 225, 227, 229, 245–246 |
| `scripts/pfusdc-h314-residual-gate.py` | 177 |
| `scripts/private-a651-pfusdc-optimized-swap-live` | 166–167, 172–173, 193–194, 287–288, 364, 394, 450 |
| `scripts/test-a666-checkpoint-vote-files.py` | 2 |
| `scripts/test-a666-parallel-checkpoint-votes.py` | 2 |
| `scripts/test-crypto-callsite-policy` | 47 |
| `scripts/test-message-protocol-vectors.py` | 71, 875, 2270 |
| `scripts/test-public-source-portability` | 27–28 |
| `scripts/testnet-config-bundle` | 331 |
| `scripts/testnet-monitor-snapshot` | 764, 841 |
| `scripts/testnet-readiness-gate` | 44–45, 51, 62, 65, 437, 439–440, 442–443, 692, 695 |
| `scripts/testnet-rpc-method-inventory` | 35 |
| `scripts/testnet-validator-doctor` | 408, 410, 412–413, 418 |
| `scripts/validator-uptime-observer.py` | 21, 38, 47, 224, 226, 234, 236, 282–283, 396 |
| `scripts/verify-cobalt-shadow-runtime` | 99 |
| `solana/deploy/recorder.py` | 71, 85 |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/evm_adapter.rs` | 1126–1127, 1130, 1175, 1438, 1443, 1447, 1468, 1489, 1494, 1498, 1534, 1629, 1636–1637, 1644, 2166, 2174, 2305, 2309–2311, 2319, 2328, 2332, 2336, 2352, 2360, 2368, 2446, 2470–2472, 2478, 2543 |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/hyperliquid_adapter.rs` | 391, 396, 404, 411, 454, 459, 463, 536, 615, 622–623, 634 |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/lib.rs` | 60 |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/monero_adapter.rs` | 112, 544, 546–547, 551, 619, 621–622, 626 |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/near_adapter.rs` | 433, 437, 444, 498, 707, 714–715, 722 |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/solana_adapter.rs` | 90, 500, 509, 586, 588–589, 591, 593 |
| `tools/nav-reserve-proof/crates/reserve-proof-cli/src/source_checkpoint.rs` | 38, 49, 52, 75, 220–221, 228–234, 241–242, 248–255, 266, 271–272, 290–291, 412–414 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/aave_v3.rs` | 1778, 1788–1789, 1804 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/bft_checkpoint.rs` | 318, 328–329, 341, 346–347, 352, 354, 358, 362, 366, 373, 375, 379, 383, 391–392, 394, 401 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/evm_chainlink_valuation.rs` | 594, 604–605, 619 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/evm_checkpoint.rs` | 655, 665, 667, 680 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/evm_spot.rs` | 405–407, 411, 739, 760, 770–771, 783, 822 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/hyperliquid_receipt.rs` | 1432, 1442–1443, 1476 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/monero_reserve.rs` | 1239, 1249–1250, 1264 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/near_receipt.rs` | 419, 1752, 1762–1763, 1775, 1897, 1902, 2194 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/solana_stake.rs` | 539, 543, 1561, 1568 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/yolo_nitro.rs` | 13, 53, 56, 58, 65, 71, 76, 82, 93, 98, 100, 114, 120, 129, 144, 159, 174, 206, 214, 223, 269, 324 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/yolo_target_proof.rs` | 90 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/src/yolo_witness.rs` | 310 |
| `tools/nav-reserve-proof/crates/reserve-proof-types/tests/fixtures/near_authenticated_age_oracle_v1.json` | 482, 487 |
| `tools/nav-reserve-proof/programs/yolo-nitro-test-guest/src/main.rs` | 20, 27 |
| `tools/nav-reserve-proof/schwab-tee/pftl_schwab_tee/nitro_attestation.py` | 6, 192, 194, 196, 201–202, 208, 210–211, 214, 216, 219, 227, 229, 237, 241, 243, 246, 248, 250, 255, 257, 259, 261, 266, 268, 270–272, 274, 280, 284, 288, 332, 346, 419, 458, 461–462, 471, 473 |
| `tools/nav-reserve-proof/schwab-tee/pftl_schwab_tee/nitro_transport.py` | 89 |
| `tools/nav-reserve-proof/schwab-tee/pftl_schwab_tee/tee_policy.py` | 45 |
| `tools/nav-reserve-proof/schwab-tee/tests/test_yolo_nitro_attestation.py` | 55, 57, 123 |
| `tools/nav-reserve-proof/schwab-tee/tests/test_yolo_nitro_cms.py` | 84, 90 |
| `tools/nav-reserve-proof/schwab-tee/tests/test_yolo_nitro_transport.py` | 101, 107 |
| `tools/nav-reserve-proof/schwab-tee/tests/yolo_nitro_fixtures.py` | 88–89 |
| `tools/pfusdc-sol-capture/src/local.rs` | 360 |
| `tools/pfusdc-sol-capture/src/public.rs` | 47, 95, 98, 155, 157, 159, 173, 179, 188 |
| `tools/pfusdc-sol-capture/src/witness.rs` | 131, 164, 171 |
| `tools/pfusdc-sol-relay/source.py` | 250, 362 |
| `tools/pfusdc-tier4-prover/src/arc_ingress_capture.rs` | 241, 260, 323, 331, 351 |
| `tools/tasknode-validator-binding/registry.py` | 74, 76, 79, 86 |
| `tools/x402-facilitator/facilitator.js` | 10, 14, 505, 521, 524, 1297 |
| `tools/x402-facilitator/server.js` | 54, 56 |
| `tools/x402-facilitator/test_x402_e2e.js` | 8, 287, 360 |
| `wallet-proxy/navswap-atomic.js` | 676 |
| `wallet-proxy/navswap-shielded.js` | 2656, 2683 |
| `wallet-proxy/test_navswap_atomic.js` | 226 |
| `wallet-web/scripts/test-pq-payments.mjs` | 180, 187–188 |
| `wallet-web/src/components/Send.jsx` | 724 |
| `wallet-web/src/components/WalletHome.jsx` | 376 |
| `wallet-web/src/lib/fastpay-recovery-store.js` | 11, 17 |
| `wallet-web/src/lib/journey-step-9-recovery.e2e.js` | 609, 690 |
| `wallet-web/src/lib/tx-builder.js` | 180, 288, 370, 386, 405–406, 414–415, 419–421, 427, 429, 449, 453, 455, 898, 928, 1004, 1054, 1063–1064, 1182, 1188, 1197–1198, 1206, 1214, 1224, 1247, 1538, 1544, 1553–1554, 1562, 1570 |
| `wallet-web/src/lib/tx-builder.test.js` | 20, 30, 1083, 1088, 1096, 1111, 1152, 1163, 1219, 1230, 1254, 1258–1259, 1298, 1310, 1596, 1819–1820 |

</details>

### Reproduce the inventory

Run from the repository root. Counts are matching lines per query. Take the union by path and line number for the complete lexical count. The second table omits only the prose-only paths described above.

```sh
# Fences and block effects: 698 matching lines in 97 files
git grep --full-name -IinE 'fastpay_?(version_?fence|fence_?origin|recovery_?decision|pre_?state_?effect)|fastpay_?speculative_?effect|ensure_fastpay_(inputs_unfenced|fence_capacity)|confirmed_fence|next_replayable_fastpay_effect_index' cd480946c5ea48a96d1ca20aafbcfe77341dc210 --
# Reveals: 114 matching lines in 27 files
git grep --full-name -IinE 'fastpay_?recovery_?reveal|reveals_overlap_inputs|fastpay_replay_owner_matches|fastpay_certificate_owner' cd480946c5ea48a96d1ca20aafbcfe77341dc210 --
# Anchors and order lookups: 203 matching lines in 16 files
git grep --full-name -IinE '(fastpay_?anchor|anchored_?fastpay|fastpay_?order_?(index|backfill)|fastpay_order_v1|write_(block|checkpoint)_anchors|missing_order_entries|expected_fastpay_(anchors|orders)|HISTORY_INDEXES(_TABLE)?|RetainedCheckpointBindingV2)' cd480946c5ea48a96d1ca20aafbcfe77341dc210 --
# Certificates and accessors: 762 matching lines in 127 files
git grep --full-name -IinE 'fastpay_?certificate|fastpay_commit_certificate|state_commitment_bytes_for_version|fastpay_ack_for_fence|fastpay_apply_outcome|owned_(certificate|recovery_status|fence_status|apply|unwrap_apply)_v3|certified_fastpay_fence|read_fastpay_ledger|load_fastpay_state|retain_fastpay_speculative_effect|rollback_fastpay_speculative_effect|prune_fastpay_speculative_wal_after_block_commit|fastpay_ledger_snapshot_sidecar|reconcile_(certified_)?fastpay_pre_state_effects|fastpay_(application_)?sequence|fastpay_order_tx_finality_from_store|account_tx_rows_for_fastpay_effect' cd480946c5ea48a96d1ca20aafbcfe77341dc210 --
# Additional reader and writer entry points: 364 matching lines in 66 files
git grep --full-name -IinE 'replay_confirmed_fastpay_fences?|fastpay_apply_response|fastpay_pre_state_effects_for_next_block|ensure_fastpay_unanchored_capacity|hydrate_fastpay_state_from_snapshot_sidecar|prewarm_fastpay_ledger_cache_from_sidecar|execute_fastpay_recovery_governance_update|apply_owned_(transfer|unwrap)_certificate_v3|verify_replayed_blocks_with_exports|validate_fastpay_pre_state_effects|execute_fastpay_recovery_decision|rollback_unanchored_fastpay_effects_for_certified_block|validate_owned_recovery_status_result|initialize_from_retained_checkpoint|build_(transparent|bridge|governance|shielded)_batch_proposal|apply_(transparent|bridge|governance|shielded)_batch_with_replay|apply_batch_with_timings_inner|apply_governance_batch_internal|apply_transactional_ordered_commit_delta|prune_retained_history|verify_logical_integrity|verify_idempotent_commit|ensure_commit_keys_absent|assert_issued_supply_ledger_inventory_complete|assert_ledger_state_commitment_inventory_complete|validate_issued_supply_custody_inventory|native_pft_supply_breakdown|block_proposal_hash_fields|tx_finality_proof_id_for_domain|state_commitment_bytes|owned_objects_with_inventory_revision' cd480946c5ea48a96d1ca20aafbcfe77341dc210 --
# Checkpoint and snapshot accessors: 95 matching lines in 26 files
git grep --full-name -IinE 'read_history_checkpoint_state_optional|validate_history_checkpoint_state|build_history_prune_journal_record|RetainedCheckpointBindingV2|validate_snapshot_manifest_files|verify_finalized_checkpoint|snapshot_import_file_max_bytes|read_bounded_snapshot_source_file|key_imported_snapshot_state|fastpay_pre_state_effects_for_next_block' cd480946c5ea48a96d1ca20aafbcfe77341dc210 --
# Unqualified certificate field: 6418 matching lines in 828 files
git grep --full-name -IinE '\bcertificate\b' cd480946c5ea48a96d1ca20aafbcfe77341dc210 --
```
