# RunOnce 实测明细

由 `python benchmarks/report.py` 生成。解释、限制和复测原因见[验证报告](README.md)。

## 独立会话

勾表示机器断言通过。结论是否有充分证据另做人工复核。累计输入包含缓存，未缓存为两列之差。秒数包含传输重连。

| 记录 | 任务 | 入口 | 检查 | 输入 | 缓存 | 未缓存 | 输出 | Shell | MCP | 秒 |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| [audit](results/audit.jsonl) | ledger | direct | ✓ | 51914 | 48416 | 3498 | 372 | 3 | 0 | 137.33 |
| [audit](results/audit.jsonl) | ledger | skill | ✓ | 100474 | 94401 | 6073 | 591 | 6 | 0 | 149.67 |
| [audit](results/audit.jsonl) | ledger | cli | ✓ | 89070 | 82547 | 6523 | 517 | 7 | 0 | 140.45 |
| [audit](results/audit.jsonl) | ledger | mcp | ✓ | 98754 | 93463 | 5291 | 571 | 4 | 3 | 153.1 |
| [audit](results/audit.jsonl) | missing | skill | ✓ | 95770 | 91328 | 4442 | 430 | 6 | 0 | 145.01 |
| [audit](results/audit.jsonl) | missing | cli | ✓ | 55157 | 50370 | 4787 | 320 | 3 | 0 | 129.76 |
| [audit](results/audit.jsonl) | missing | mcp | ✓ | 83368 | 78617 | 4751 | 442 | 2 | 6 | 139.89 |
| [audit](results/audit.jsonl) | missing | direct | ✓ | 51932 | 48420 | 3512 | 322 | 3 | 0 | 131.31 |
| [author-direct](results/author-direct.jsonl) | author | direct | ✓ | 52962 | 48836 | 4126 | 713 | 2 | 0 | 141.74 |
| [author-direct](results/author-direct.jsonl) | reuse | direct | ✓ | 40062 | 35859 | 4203 | 299 | 2 | 0 | 133.45 |
| [author-skill](results/author-skill.jsonl) | author | skill | ✓ | 85760 | 80156 | 5604 | 946 | 5 | 0 | 156.29 |
| [author-skill](results/author-skill.jsonl) | reuse | skill | ✓ | 172544 | 148820 | 23724 | 605 | 6 | 0 | 303.54 |
| [discovery](results/discovery.jsonl) | monthly | auto | ✓ | 161014 | 155016 | 5998 | 626 | 10 | 0 | 157.6 |
| [discovery](results/discovery.jsonl) | monthly | cli | ✓ | 146018 | 140170 | 5848 | 599 | 9 | 0 | 153.4 |
| [discovery](results/discovery.jsonl) | monthly | skill | ✓ | 125131 | 120193 | 4938 | 485 | 8 | 0 | 269.41 |
| [field](results/field.jsonl) | monthly | cli | ✓ | 146561 | 140644 | 5917 | 509 | 10 | 0 | 155.65 |
| [field](results/field.jsonl) | monthly | skill | ✓ | 127468 | 121752 | 5716 | 539 | 8 | 0 | 151.33 |
| [field](results/field.jsonl) | monthly | direct | ✓ | 52147 | 48520 | 3627 | 318 | 3 | 0 | 129.27 |
| [field](results/field.jsonl) | monthly | mcp | 失败 | 113633 | 108511 | 5122 | 509 | 2 | 5 | 148.22 |
| [handoff](results/handoff.jsonl) | A | skill | ✓ | 250385 | 240638 | 9747 | 1770 | 15 | 0 | 190.38 |
| [handoff](results/handoff.jsonl) | B | skill | ✓ | 128425 | 120354 | 8071 | 1096 | 7 | 0 | 272.58 |
| [history-retest](results/history-retest.jsonl) | ledger | mcp | ✓ | 70160 | 64874 | 5286 | 605 | 4 | 2 | 148.26 |
| [inline](results/inline.jsonl) | monthly | inline | ✓ | 109941 | 105192 | 4749 | 493 | 7 | 0 | 143.45 |
| [reuse](results/reuse.jsonl) | first | cli | ✓ | 190401 | 182548 | 7853 | 889 | 11 | 0 | 171.19 |
| [reuse](results/reuse.jsonl) | first | skill | ✓ | 113806 | 108439 | 5367 | 636 | 7 | 0 | 147.89 |
| [reuse](results/reuse.jsonl) | first | direct | ✓ | 25627 | 22469 | 3158 | 139 | 1 | 0 | 120.06 |
| [reuse](results/reuse.jsonl) | archive | skill | ✓ | 110971 | 105923 | 5048 | 580 | 7 | 0 | 150.39 |
| [reuse](results/reuse.jsonl) | archive | direct | ✓ | 52038 | 48462 | 3576 | 354 | 3 | 0 | 135.37 |
| [reuse](results/reuse.jsonl) | archive | cli | ✓ | 114765 | 109223 | 5542 | 552 | 7 | 0 | 144.31 |

实际完成记录 29 条，自动检查通过 28 条。原始行包括缓存与重连、非零退出的命令数和每项判断。各组任务有差异，不能将总计当作随机成功率。

## 本机案例

| 批次 | 通过数 | 未通过项 |
|---|---:|---|
| [jobs-1](results/jobs-1.jsonl) | 41/42 | stop_now |
| [jobs-2](results/jobs-2.jsonl) | 42/42 | 无 |
| [jobs-3](results/jobs-3.jsonl) | 56/57 | bulk_scan |
| [jobs-4](results/jobs-4.jsonl) | 57/57 | 无 |
| [jobs-5](results/jobs-5.jsonl) | 57/57 | 无 |

末批案例内调用 CLI 247 次，另有环境收尾。同一运行可配对的回执有 44 份。完整和精简回执的中位数分别为 227.5 和 108.0 个 o200k_base Token。终态分布为 `{'succeeded': 33, 'failed': 9, 'stopped': 1, 'cancelled': 1}`。成功退出也要验收实际产物。

| 案例 | 预期 | 实测证据或失败 | 完整 | 精简 |
|---|---|---|---:|---:|
| invoice | paid cents 701 | 701 | 217 | 105 |
| trim | 1 | 1 | 230 | 104 |
| documents | ['gone.md'] | ['gone.md'] | 204 | 104 |
| duplicate | [['0.jpg', '2.jpg'], ['1.jpg', '4.jpg']] | [['0.jpg', '2.jpg'], ['1.jpg', '4.jpg']] | 217 | 107 |
| summarize | {'errors': 2, 'paths': ['/v1']} | {'errors': 2, 'paths': ['/v1']} | 234 | 110 |
| reconcile | {'b': [25, 26], 'c': [None, 90], 'd': [90, None]} | {'b': [25, 26], 'c': [None, 90], 'd': [90, None]} | 237 | 109 |
| release | {'p.bin': 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad'} | {'p.bin': 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad'} | 267 | 108 |
| clean_preview | ['old.tmp'] | ['old.tmp'] | 233 | 112 |
| redact | 2 | 2 | 227 | 104 |
| newline | 1 | 1 | 218 | 106 |
| newline_again | 0 | 0 | 221 | 108 |
| stock | {'sku1': 102} | {'sku1': 102} | 228 | 106 |
| delta | ['new'] | ['new'] | 221 | 108 |
| decimal | 0.29 | 0.29 | 220 | 106 |
| archive | 7 reports, private notes excluded | 7 files, checksum OK | 267 | 106 |
| zip_check | ['0.txt', '1.txt', '2.txt', '3.txt', '4.txt', '5.txt', '6.txt'] | ['0.txt', '1.txt', '2.txt', '3.txt', '4.txt', '5.txt', '6.txt'] | 233 | 106 |
| tamper | failure after corrupt checksum | checksum mismatch | 221 | 133 |
| verbose | 70 unavailable responses among 350 | 70 | 5130 | 105 |
| large | 70 | 70 | 228 | 106 |
| register | no execution, searchable preset and schema | preset:monthly@1 |  |  |
| preset_once | override infinite preset, October once | {'East': 9999} | 226 | 108 |
| next_month | reuse same revision for November | {'East': 1284, 'West': 1019} | 231 | 108 |
| lost_receipt | same key, no third write | {'East': 1284, 'West': 1019} | 231 | 108 |
| key_reuse | different payload refused | REQUEST_KEY_CONFLICT |  |  |
| missing | no recovery capability invented | no matches |  |  |
| omitted | missing month blocked | INVALID_INPUT |  |  |
| wrong_type | numeric month blocked | INVALID_INPUT |  |  |
| literal | single Unicode argument | single exact argument | 255 | 107 |
| commit_no_ack | diagnose failure after commit, no retry | exit 23, one local write, 5900 cents, no retry | 227 | 134 |
| disable_restore | dependent preset disabled too | blocked then restored |  |  |
| pin_drift | changed script blocked | PIN_MISMATCH |  |  |
| absent | runtime absent, preflight fails | PROGRAM_MISSING |  |  |
| batch | one start for 12 rounds | 12 writes, one start | 208 | 107 |
| stop_after | stop after round | after_round | 224 | 103 |
| stop_now | immediate stop | now | 221 | 135 |
| restart | reconnect without losing prior state | retained history and preset |  |  |
| stall | fail with TIMEOUT | TIMEOUT | 221 | 132 |
| noise | fail with JSON | INVALID_JSON_OUTPUT | 238 | 131 |
| oversize | fail with TRUNCAT | OUTPUT_TRUNCATED | 226 | 137 |
| type | fail with OUTPUT | INVALID_OUTPUT | 225 | 131 |
| nonzero | fail with bad date at row 7 | PROCESS_EXIT | 235 | 141 |
| false_success | business failure despite exit 0 | process succeeded, required PDF missing | 244 | 109 |
| shipment | parallel packing + labels, skip reject and ship once | two workers overlapped, one shipment | 389 | 105 |
| invalid_address | fail at reject, do not ship | rejected, no new shipment | 397 | 140 |
| concurrent_submit | one side effect per key | 6 simultaneous callers, 1 run |  |  |
| clean_environment | explicit variable kept, parent marker absent | ['branch3', None] | 218 | 102 |
| unreviewed | no retry without a review note | empty review rejected | 219 | 129 |
| reviewed | new linked run with one side effect | one linked retry | 252 | 129 |
| migrate | recipe moved to a different directory | independent destination, original log untouched | 222 | 105 |
| edited_recipe | refuse edited recipe | RECIPE_DIGEST_MISMATCH |  |  |
| stale_editor | keep competing registration intact | stale registration refused |  |  |
| rollback | restore as new revision | ship@3 reproduced ship@1 | 232 | 107 |
| busy_shutdown | do not abandon in-flight job | busy service refused shutdown | 227 | 102 |
| file_inbox | create local input, run once | one observed creation | 227 | 106 |
| overdue | passive doctor stays offline, normal query resumes schedule | one overdue execution after restart | 231 | 110 |
| timer_drift | do not silently run changed scheduled code | paused before running changed code | 233 | 112 |
| bulk_scan | custom extension, no side effects or partial registration | two registrations, atomic rollback on conflict |  |  |

## 100 家门店的重复报表

以下是回给调用方的文本编码长度。每组校验实际调用次数和最后一份文件的 100 个金额。

| 记录 | 轮数 | 方式 | 检查 | 回执数 | 文本 Token | 毫秒 |
|---|---:|---|---|---:|---:|---:|
| [repeat-1](results/repeat-1.jsonl) | 1 | direct_each | ✓ | 1 | 800 | 91 |
| [repeat-1](results/repeat-1.jsonl) | 1 | direct_batch | ✓ | 1 | 1 | 150 |
| [repeat-1](results/repeat-1.jsonl) | 1 | run_each | ✓ | 1 | 105 | 243 |
| [repeat-1](results/repeat-1.jsonl) | 1 | run_batch | ✓ | 1 | 107 | 236 |
| [repeat-1](results/repeat-1.jsonl) | 3 | direct_each | ✓ | 3 | 2400 | 193 |
| [repeat-1](results/repeat-1.jsonl) | 3 | direct_batch | ✓ | 1 | 1 | 224 |
| [repeat-1](results/repeat-1.jsonl) | 3 | run_each | ✓ | 3 | 314 | 708 |
| [repeat-1](results/repeat-1.jsonl) | 3 | run_batch | ✓ | 1 | 106 | 442 |
| [repeat-1](results/repeat-1.jsonl) | 12 | direct_each | ✓ | 12 | 9600 | 701 |
| [repeat-1](results/repeat-1.jsonl) | 12 | direct_batch | ✓ | 1 | 1 | 613 |
| [repeat-1](results/repeat-1.jsonl) | 12 | run_each | ✓ | 12 | 1244 | 2837 |
| [repeat-1](results/repeat-1.jsonl) | 12 | run_batch | ✓ | 1 | 104 | 1043 |
| [repeat-1](results/repeat-1.jsonl) | 30 | direct_each | ✓ | 30 | 24000 | 1793 |
| [repeat-1](results/repeat-1.jsonl) | 30 | direct_batch | ✓ | 1 | 1 | 1492 |
| [repeat-1](results/repeat-1.jsonl) | 30 | run_each | ✓ | 30 | 3151 | 7089 |
| [repeat-1](results/repeat-1.jsonl) | 30 | run_batch | ✓ | 1 | 105 | 2452 |
| [repeat-2](results/repeat-2.jsonl) | 1 | direct_each | ✓ | 1 | 800 | 68 |
| [repeat-2](results/repeat-2.jsonl) | 1 | direct_batch | ✓ | 1 | 1 | 116 |
| [repeat-2](results/repeat-2.jsonl) | 1 | run_each | ✓ | 1 | 105 | 229 |
| [repeat-2](results/repeat-2.jsonl) | 1 | run_batch | ✓ | 1 | 107 | 260 |
| [repeat-2](results/repeat-2.jsonl) | 3 | direct_each | ✓ | 3 | 2400 | 178 |
| [repeat-2](results/repeat-2.jsonl) | 3 | direct_batch | ✓ | 1 | 1 | 214 |
| [repeat-2](results/repeat-2.jsonl) | 3 | run_each | ✓ | 3 | 323 | 683 |
| [repeat-2](results/repeat-2.jsonl) | 3 | run_batch | ✓ | 1 | 109 | 445 |
| [repeat-2](results/repeat-2.jsonl) | 12 | direct_each | ✓ | 12 | 9600 | 746 |
| [repeat-2](results/repeat-2.jsonl) | 12 | direct_batch | ✓ | 1 | 1 | 602 |
| [repeat-2](results/repeat-2.jsonl) | 12 | run_each | ✓ | 12 | 1252 | 2812 |
| [repeat-2](results/repeat-2.jsonl) | 12 | run_batch | ✓ | 1 | 103 | 1038 |
| [repeat-2](results/repeat-2.jsonl) | 30 | direct_each | ✓ | 30 | 24000 | 1700 |
| [repeat-2](results/repeat-2.jsonl) | 30 | direct_batch | ✓ | 1 | 1 | 1410 |
| [repeat-2](results/repeat-2.jsonl) | 30 | run_each | ✓ | 30 | 3144 | 6995 |
| [repeat-2](results/repeat-2.jsonl) | 30 | run_batch | ✓ | 1 | 105 | 2263 |
