# SWE-bench Verified Benchmark Report

- **Provider / Model:** `opencode-go` / `deepseek-v4.1-flash`
- **Tasks:** 20
- **Harnesses:** `ruy`, `pi`, `opencode`, `codex`, `fx`
- **Updated:** 2026-12-24 23:17:39 UTC

## Per-Harness Summary

| Harness | Resolved | Resolve Rate | Avg Duration | Avg Total Tokens | Cache Hit % | Tool Calls | Tool Error Rate |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `ruy` | 18/20 | 90.0% | 89.3s | 378.6k | 93.7% | 485 | 0.4% |
| `pi` | 19/20 | 95.0% | 67.7s | 282.8k | 90.3% | 369 | 12.2% |
| `opencode` | 18/20 | 90.0% | 43.7s | 375.8k | 92.0% | 339 | 0.0% |
| `codex` | 19/20 | 95.0% | 105.3s | 588.0k | 93.1% | 623 | 13.3% |
| `fx` | 16/20 | 80.0% | 54.6s | 333.0k | 90.6% | 411 | 12.2% |

## Per-Task Matrix

| # | Instance ID | Repo | `ruy` | `pi` | `opencode` | `codex` | `fx` |
| ---: | --- | --- | --- | --- | --- | --- | --- |
| 1 | `astropy__astropy-14096` | astropy/astropy | **PASS** (70.6s, 177.8k, 0 err) | **PASS** (62.0s, 198.1k, 1 err) | **PASS** (35.3s, 314.6k, 0 err) | **PASS** (94.9s, 607.5k, 2 err) | **PASS** (45.7s, 181.9k, 3 err) |
| 2 | `astropy__astropy-7606` | astropy/astropy | FAIL (25.0s, 67.8k, 0 err) | FAIL (37.3s, 103.7k, 2 err) | FAIL (23.7s, 147.0k, 0 err) | FAIL (127.1s, 713.5k, 9 err) | FAIL (42.9s, 193.2k, 4 err) |
| 3 | `astropy__astropy-8707` | astropy/astropy | **PASS** (59.7s, 150.1k, 0 err) | **PASS** (92.2s, 342.1k, 3 err) | **PASS** (36.2s, 244.7k, 0 err) | **PASS** (200.7s, 1214.4k, 8 err) | **PASS** (54.8s, 588.5k, 3 err) |
| 4 | `astropy__astropy-8872` | astropy/astropy | **PASS** (127.2s, 315.2k, 1 err) | **PASS** (47.8s, 189.2k, 2 err) | **PASS** (50.9s, 291.9k, 0 err) | **PASS** (152.4s, 590.5k, 6 err) | **PASS** (87.7s, 387.0k, 4 err) |
| 5 | `django__django-11211` | django/django | **PASS** (161.8s, 802.0k, 0 err) | **PASS** (61.4s, 397.7k, 5 err) | **PASS** (49.7s, 399.9k, 0 err) | **PASS** (68.5s, 343.9k, 3 err) | **PASS** (76.9s, 666.2k, 0 err) |
| 6 | `django__django-12273` | django/django | **PASS** (161.1s, 564.2k, 0 err) | **PASS** (57.5s, 300.8k, 2 err) | **PASS** (88.8s, 803.7k, 0 err) | **PASS** (106.3s, 605.3k, 3 err) | **PASS** (74.2s, 383.9k, 3 err) |
| 7 | `django__django-12774` | django/django | **PASS** (29.5s, 127.0k, 0 err) | **PASS** (50.3s, 114.1k, 1 err) | **PASS** (34.3s, 213.9k, 0 err) | **PASS** (93.8s, 268.9k, 2 err) | **PASS** (46.3s, 269.1k, 3 err) |
| 8 | `django__django-16901` | django/django | **PASS** (34.2s, 66.3k, 0 err) | **PASS** (57.4s, 308.1k, 1 err) | **PASS** (48.3s, 362.5k, 0 err) | **PASS** (89.7s, 520.5k, 3 err) | **PASS** (44.5s, 238.0k, 3 err) |
| 9 | `matplotlib__matplotlib-23314` | matplotlib/matplotlib | **PASS** (25.4s, 58.9k, 0 err) | **PASS** (35.2s, 203.1k, 2 err) | **PASS** (16.8s, 135.4k, 0 err) | **PASS** (88.8s, 344.6k, 5 err) | FAIL (2.0s, 0, 0 err, empty_patch) |
| 10 | `matplotlib__matplotlib-24627` | matplotlib/matplotlib | TIMEOUT (240.0s, 1394.5k, 0 err, empty_patch) | **PASS** (135.2s, 620.0k, 3 err) | **PASS** (37.3s, 249.2k, 0 err) | **PASS** (175.0s, 1225.7k, 6 err) | **PASS** (72.5s, 302.4k, 5 err) |
| 11 | `matplotlib__matplotlib-25960` | matplotlib/matplotlib | **PASS** (240.0s, 1374.6k, 0 err) | **PASS** (103.5s, 500.2k, 2 err) | **PASS** (77.7s, 766.3k, 0 err) | **PASS** (145.9s, 899.8k, 5 err) | **PASS** (80.9s, 693.7k, 3 err) |
| 12 | `matplotlib__matplotlib-26342` | matplotlib/matplotlib | **PASS** (36.5s, 99.8k, 0 err) | **PASS** (74.7s, 202.4k, 3 err) | **PASS** (34.4s, 366.4k, 0 err) | **PASS** (88.3s, 456.6k, 2 err) | **PASS** (53.1s, 469.5k, 3 err) |
| 13 | `mwaskom__seaborn-3069` | mwaskom/seaborn | **PASS** (30.6s, 176.6k, 0 err) | **PASS** (69.6s, 352.4k, 2 err) | **PASS** (32.5s, 295.4k, 0 err) | **PASS** (107.7s, 694.4k, 4 err) | **PASS** (48.5s, 510.3k, 2 err) |
| 14 | `mwaskom__seaborn-3187` | mwaskom/seaborn | **PASS** (143.8s, 831.7k, 1 err) | **PASS** (149.7s, 522.5k, 4 err) | FAIL (31.4s, 266.6k, 0 err) | **PASS** (102.0s, 481.8k, 5 err) | FAIL (53.2s, 321.2k, 4 err) |
| 15 | `pallets__flask-5014` | pallets/flask | **PASS** (20.1s, 25.7k, 0 err) | **PASS** (21.1s, 85.6k, 1 err) | **PASS** (13.3s, 113.0k, 0 err) | **PASS** (23.0s, 107.8k, 2 err) | **PASS** (17.1s, 57.8k, 2 err) |
| 16 | `psf__requests-1766` | psf/requests | **PASS** (61.7s, 94.5k, 0 err) | **PASS** (31.4s, 134.1k, 1 err) | **PASS** (25.2s, 169.5k, 0 err) | **PASS** (44.9s, 194.9k, 2 err) | **PASS** (32.7s, 124.7k, 3 err) |
| 17 | `psf__requests-2931` | psf/requests | **PASS** (25.0s, 93.4k, 0 err) | **PASS** (21.9s, 141.9k, 3 err) | **PASS** (24.1s, 231.7k, 0 err) | **PASS** (47.2s, 277.8k, 4 err) | **PASS** (37.7s, 166.7k, 2 err) |
| 18 | `psf__requests-6028` | psf/requests | **PASS** (113.5s, 325.9k, 0 err) | **PASS** (102.9s, 248.2k, 3 err) | **PASS** (26.6s, 341.3k, 0 err) | **PASS** (43.3s, 254.8k, 4 err) | **PASS** (62.0s, 293.2k, 1 err) |
| 19 | `pydata__xarray-2905` | pydata/xarray | **PASS** (143.8s, 662.0k, 0 err) | **PASS** (60.0s, 347.1k, 2 err) | **PASS** (68.4s, 763.8k, 0 err) | **PASS** (187.0s, 1148.3k, 6 err) | FAIL (1.3s, 0, 0 err, empty_patch) |
| 20 | `pydata__xarray-3095` | pydata/xarray | **PASS** (36.4s, 163.4k, 0 err) | **PASS** (83.7s, 345.5k, 2 err) | **PASS** (120.1s, 1038.2k, 0 err) | **PASS** (120.0s, 808.4k, 2 err) | **PASS** (157.9s, 812.0k, 2 err) |
