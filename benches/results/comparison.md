# Benchmark comparison: base vs HEAD

- **Base:** `cc337b8` "Add synthetic benchmarks with allocation counting". This is the first commit after `release/0.1.0-final`, the earliest commit that has the benches.
- **HEAD:** `d2ac0fb` "Serialize option set bodies from the caller's map without cloning it". It was measured from a clean detached checkout, so uncommitted work in the branch worktree is not included.
- **Machine:** Apple M4 Pro, 14 cores, stable toolchain, `cargo bench --locked --offline --all-features` with the bench profile unstripped. Load average was 2.4–3.2 from other work on the machine.
- **Runs:** 3 runs per side, interleaved base1, head1, base2, head2, base3, head3, so slow drift on the machine affects both sides equally. Each side had its own target dir.
- **Columns:** "base median" and "head median" are the median of the three run medians. "noise ±" is the larger of the two sides' range of run medians as a percentage, with a 2 % floor. "allocs/iter" is the median of the three runs. Allocation counts of CPU benches are deterministic.
- **Verdict:** a bench is "slower" or "faster" when the delta is outside the noise. "allocs↑" and "allocs↓" mark a change in the allocation count.
- **Fixed-load runner:** the runs used `tools/bench.sh`'s cargo commands one bench binary at a time. The runner waited for TIME_WAIT sockets to drop below 2000 before each binary. Without that wait, `call/concurrent1000_unbounded` fills the ephemeral port range (about 16k connections), and the next binary (`e2e_batch` or `e2e_multipart`) fails with `AddrNotAvailable`. That failure happens on base and HEAD alike.
- **`call/concurrent1000_*`:** the run-to-run spread is 27–400 %, and `concurrent1000_unbounded` reports thousands of `failed_calls` in some runs on both sides. These rows show the state of the OS socket table, not the SDK. Read only their allocation counts.

| bench | base median | head median | delta | noise ± | allocs/iter base | allocs/iter head | verdict |
|---|---:|---:|---:|---:|---:|---:|---|
| batch/build50_deal_add | 632.121 us | 287.097 us | -54.6% | 3.2% | 19219.0 | 5715.0 | faster allocs↓ |
| batch/prepare50_deal_add | 499.847 us | 144.630 us | -71.1% | 2.0% | 13659.0 | 155.0 | faster allocs↓ |
| batch/prepare50_deep_nested | 2.779 ms | 1.185 ms | -57.4% | 3.6% | 61209.0 | 208.0 | faster allocs↓ |
| batch/build5000_deal_add | 13.756 ms | 14.217 ms | +3.4% | 2.0% | 559025.0 | 559025.0 | **slower** |
| batch/prepare5000_deal_add | 53.379 ms | 15.012 ms | -71.9% | 8.2% | 1483806.0 | 15406.0 | faster allocs↓ |
| batch/chunks5000_deep_clone | 11.125 ms | 11.507 ms | +3.4% | 8.9% | 550201.0 | 545201.0 | noise allocs↓ |
| response/decode_value_1k | 5.231 us | 5.366 us | +2.6% | 6.4% | 138.0 | 138.0 | noise |
| response/decode_typed10of61_1k | 1.555 us | 1.610 us | +3.5% | 3.9% | 10.0 | 10.0 | noise |
| response/decode_rawrows_1k | 2.489 us | 2.510 us | +0.9% | 2.0% | 2.0 | 2.0 | noise |
| response/is_empty_1k | 5.380 us | 1.8 ns | -100.0% | 5.6% | 138.0 | 0.0 | faster allocs↓ |
| response/lookup_index_last_1k | 7.798 us | 7.019 us | -10.0% | 2.0% | 67.0 | 9.0 | faster allocs↓ |
| response/lookup_index_first_1k | 7.753 us | 6.987 us | -9.9% | 2.3% | 67.0 | 9.0 | faster allocs↓ |
| response/decode_value_1m | 2.719 ms | 2.759 ms | +1.5% | 2.0% | 70898.0 | 70898.0 | noise |
| response/decode_typed10of61_1m | 775.038 us | 780.230 us | +0.7% | 2.0% | 3186.0 | 3186.0 | noise |
| response/decode_rawrows_1m | 1.307 ms | 1.303 ms | -0.3% | 2.2% | 538.0 | 538.0 | noise |
| response/is_empty_1m | 2.766 ms | 1.8 ns | -100.0% | 2.0% | 70898.0 | 0.0 | faster allocs↓ |
| response/lookup_index_last_1m | 1.300 ms | 1.313 ms | +1.0% | 2.0% | 67.0 | 9.0 | noise allocs↓ |
| response/lookup_index_first_1m | 1.309 ms | 7.031 us | -99.5% | 2.5% | 67.0 | 10.0 | faster allocs↓ |
| response/decode_value_10m | 28.483 ms | 29.279 ms | +2.8% | 2.0% | 708607.0 | 708607.0 | **slower** |
| response/decode_typed10of61_10m | 7.842 ms | 7.713 ms | -1.6% | 2.0% | 31743.0 | 31743.0 | noise |
| response/decode_rawrows_10m | 13.017 ms | 13.076 ms | +0.5% | 2.3% | 5300.0 | 5300.0 | noise |
| response/is_empty_10m | 28.993 ms | 1.8 ns | -100.0% | 16.7% | 708607.0 | 0.0 | faster allocs↓ |
| response/lookup_index_last_10m | 13.035 ms | 13.106 ms | +0.5% | 2.3% | 67.0 | 9.0 | noise allocs↓ |
| response/lookup_index_first_10m | 13.068 ms | 7.064 us | -99.9% | 2.0% | 67.0 | 10.0 | faster allocs↓ |
| response/lookup_keys_row10 | 959.5 ns | 1.009 us | +5.2% | 2.0% | 14.0 | 14.0 | **slower** |
| response/lookup_path_id_row10 | 815.6 ns | 682.4 ns | -16.3% | 2.1% | 13.0 | 3.0 | faster allocs↓ |
| response/lookup_path_fold_id_row10 | 837.7 ns | 707.1 ns | -15.6% | 2.0% | 13.0 | 3.0 | faster allocs↓ |
| response/lookup_keys_row61 | 6.966 us | 7.053 us | +1.2% | 2.0% | 68.0 | 68.0 | noise |
| response/lookup_path_id_row61 | 5.152 us | 4.353 us | -15.5% | 2.0% | 67.0 | 6.0 | faster allocs↓ |
| response/lookup_path_fold_id_row61 | 5.302 us | 4.412 us | -16.8% | 2.0% | 67.0 | 6.0 | faster allocs↓ |
| response/lookup_keys_row200 | 22.495 us | 22.643 us | +0.7% | 2.0% | 208.0 | 208.0 | noise |
| response/lookup_path_id_row200 | 14.898 us | 12.045 us | -19.2% | 2.0% | 207.0 | 7.0 | faster allocs↓ |
| response/lookup_path_fold_id_row200 | 15.227 us | 12.374 us | -18.7% | 2.0% | 207.0 | 7.0 | faster allocs↓ |
| response/unwrap_key_items_2x1m | 2.644 ms | 2.673 ms | +1.1% | 18.1% | 8.0 | 4.0 | noise allocs↓ |
| response/lookup_iterate_all_133rows_256k | 43.107 ms | 21.876 ms | -49.3% | 3.4% | 0.0 | 531.0 | faster allocs↑ |
| app/parse_form_typical | 5.859 us | 5.036 us | -14.0% | 2.7% | 159.0 | 109.0 | faster allocs↓ |
| app/parse_form_dense_list_20k | 7.900 ms | 5.298 ms | -32.9% | 4.7% | 230184.0 | 110141.0 | faster allocs↓ |
| app/parse_form_5000x10_segments | 5.466 ms | 4.372 ms | -20.0% | 2.7% | 132629.0 | 62585.0 | faster allocs↓ |
| app/parse_json_typical | 1.525 us | 939.2 ns | -38.4% | 2.4% | 35.0 | 21.0 | faster allocs↓ |
| call/profile_tiny | 61.608 us | 61.689 us | +0.1% | 2.0% | 63.0 | 58.0 | noise allocs↓ |
| call/params_typical_1k | 61.553 us | 62.133 us | +0.9% | 2.0% | 65.0 | 60.0 | noise allocs↓ |
| call/params_large_1m | 438.814 us | 424.880 us | -3.2% | 2.7% | 64.0 | 59.0 | faster allocs↓ |
| call/params_large_8m | 3.945 ms | 3.861 ms | -2.1% | 2.0% | 64.0 | 59.0 | faster allocs↓ |
| call/response_1m | 1.567 ms | 1.567 ms | +0.0% | 2.0% | 81.3 | 76.2 | noise allocs↓ |
| call/response_10m | 15.681 ms | 15.671 ms | -0.1% | 2.0% | 206.2 | 204.1 | noise allocs↓ |
| call/retry_qle_x2_params_1m | 5.227 ms | 5.467 ms | +4.6% | 7.9% | 182.0 | 173.0 | noise allocs↓ |
| call/retry_qle_x2_tiny | 3.888 ms | 3.899 ms | +0.3% | 14.1% | 181.0 | 172.1 | noise allocs↓ |
| call/concurrent1000_limit64 | 29.120 ms | 24.282 ms | -16.6% | 32.7% | 77963.0 | 72705.1 | noise allocs↓ |
| call/concurrent1000_limit64_per_call | 1.711 ms | 1.598 ms | -6.6% | 27.4% | 78.0 | 72.7 | noise allocs↓ |
| call/concurrent1000_unbounded | 396.243 ms | 141.679 ms | -64.2% | 414.6% | 66462.7 | 64213.5 | noise allocs↓ |
| call/concurrent1000_unbounded_per_call | 43.120 ms | 17.556 ms | -59.3% | 213.1% | 78.7 | 73.0 | noise allocs↓ |
| batch_e2e/call50_deal_add | 804.615 us | 425.485 us | -47.1% | 2.0% | 19726.0 | 5960.0 | faster allocs↓ |
| batch_e2e/call50_list_5mb | 19.933 ms | 13.474 ms | -32.4% | 2.0% | 1338.0 | 425.2 | faster allocs↓ |
| batch_e2e/call50_half_errors | 127.100 us | 106.261 us | -16.4% | 2.0% | 1092.0 | 547.0 | faster allocs↓ |
| batch_e2e/chunked5000_deal_add | 74.689 ms | 26.464 ms | -64.6% | 2.0% | 1533530.0 | 38930.0 | faster allocs↓ |
| batch_e2e/v3_call50_get | 486.476 us | 483.104 us | -0.7% | 2.0% | 284.3 | 178.1 | noise allocs↓ |
| pager/pages_10k | 31.016 ms | 31.025 ms | +0.0% | 2.0% | 24607.0 | 23007.0 | noise allocs↓ |
| pager/pages_100k | 310.724 ms | 310.679 ms | -0.0% | 2.0% | 246007.3 | 230008.0 | noise allocs↓ |
| pager/take_100k | 311.636 ms | 312.270 ms | +0.2% | 2.0% | 244019.0 | 230018.3 | noise allocs↓ |
| pager/scan_100k | 517.203 ms | 379.345 ms | -26.7% | 2.0% | 2748084.0 | 332077.0 | faster allocs↓ |
| multipart/file_5m | 646.770 us | 597.479 us | -7.6% | 5.7% | 107.1 | 100.1 | faster allocs↓ |
| multipart/base64_file_5m | 2.628 ms | 2.662 ms | +1.3% | 2.0% | 110.1 | 106.1 | noise allocs↓ |
| multipart/file_5m_retry_qle_x2 | 6.669 ms | 6.802 ms | +2.0% | 7.3% | 317.2 | 306.2 | noise allocs↓ |
| multipart/base64_file_5m_retry_qle_x2 | 10.877 ms | 8.842 ms | -18.7% | 2.3% | 326.2 | 318.3 | faster allocs↓ |
| pager/pages_wrapped_100k | — | 310.889 ms | new | | — | 230007.3 | head only |
| pager/pages_row_path_100k | — | 310.991 ms | new | | — | 230010.0 | head only |
| blocking/profile_tiny | — | 60.256 us | new | | — | 58.0 | head only |
| blocking/async_profile_tiny | — | 60.415 us | new | | — | 58.0 | head only |
| blocking/threads14_list_1m | — | 10.524 ms | new | | — | 3937.6 | head only |
| blocking/async_tasks14_list_1m | — | 12.637 ms | new | | — | 4157.0 | head only |


## Slower than noise or more allocations

Each slowdown was re-checked with 5 extra alternating rounds (base, head, base, head, ...). All of them reproduced in 5 of 5 rounds.

| bench | base | head | delta | allocs | cause |
|---|---:|---:|---:|---|---|
| batch/build5000_deal_add | 13.66 ms | 14.18 ms | +3.5 % | 559025 = 559025 | `Batch::add` now stores the method as `Arc<str>` (0951e68). That costs about 95 ns per `add` when the method name is built and dropped. It pays off as soon as the batch is prepared: build50 with prepare is 55 % faster and chunked5000 is 65 % faster. |
| response/lookup_keys_row10 | 0.96 us | 1.01 us | +5–6.5 % | 14 = 14 | `lookup::keys` now goes through `Cow` keys and calls `into_owned` (dfef248). The allocation count is the same, but there is an extra pass. The effect is lost in the noise at 61 and 200 fields. |
| response/decode_value_10m | 27.9 ms | 28.6 ms | +2.5 % | 708607 = 708607 | No SDK code on this path changed between the commits; `src/response` changed only in `lookup.rs`. This is most likely code layout or alignment, not a code regression. |
| response/lookup_iterate_all_133rows_256k | 43.1 ms | 21.9 ms | −49 % | 0 → 531 | A slice-index lookup now stops early by returning `serde_json::Error::custom("found")` (fc3d1af). That allocates about 4 times per lookup, but the lookup is twice as fast. |
