# R0 E2E Re-Classification v2 — dedicated-phase reruns (2026-12-08)

Supersedes the classification in `e2e-results.txt` (which is preserved unchanged as the record of the
first single-server run). Method per Codex review on PR #6: classify by the **recorded stopping
error**, rerun in the **dedicated server phase** the repo's own harness defines
(`scripts/test-e2e-local.sh`, `phase_for_test`), with per-phase `postgresql.auto.conf` clearing,
fresh extension recreation, and isolated-role cleanup where required.

Rerun harness: local adaptation of the repo's phase model on the sandbox PostgreSQL 17.6 source
build (no Docker). **Reconciliation of the first-run record.** `e2e-results.txt` (preserved unchanged) has the header
"29 FAIL"; its category lines cover only 28 by name, because two failing tests left logs without an
`ERROR` marker: `00_requires_shared_preload` (log absent — the extension already existed) and
`83_multi_database_same_oid` (single file-not-found line, above). The intermediate corrected
classification on the PR branch (commit 63cf185) listed only 25 by name — it dropped
`69_http_allowed_domains`, `69_http_options`, `70_http_allowed_domains_empty` (found by Codex/Claude
review) plus the same `83`. 25 + 4 = 29; every test is accounted for in the table below.

External egress verified working (`https://httpbingo.org` and `https://example.com`
return 200); earlier HTTP failures were caused by the missing `pg_durable.http_allowed_domains`
allowlist GUC that the standard phase sets, not by the network.

## Verdict table (all 29 formerly-failing tests)

| Test | First-run stopping error | Phase / fix applied | Rerun | Log |
|---|---|---|---|---|
| 00_requires_shared_preload | extension already exists (ordering) | no-preload phase; extension dropped *while preloaded* before restart without preload | **PASS** | phase-rerun/00_requires_shared_preload.log |
| 04_variables_and_results | HTTP vars status=failed (no allowlist) | standard phase + full Azure/httpbingo allowlist | **PASS** | phase-rerun/04_variables_and_results.log |
| 06_http_and_ssrf | HTTP GET status=failed (no allowlist) | standard phase + allowlist | **PASS** | phase-rerun/06_http_and_ssrf.log |
| 17_superuser_guc | superuser instances enabled | superuser-guc-off phase (GUC removed) | **PASS** | phase-rerun/17_superuser_guc.log |
| 45_connection_limit_timeout | victim status completed, expected failed | connlimit-timeout phase (max_user_connections=1, execution_acquire_timeout=2) | **PASS** | phase-rerun/45_connection_limit_timeout.log |
| 46_connection_limit_startup_validation | worker became ready despite max_duroxide_connections=1 | connlimit-startup phase (GUC set at start) | **PASS** (playground setup itself fails under the limit, as expected; target test passes) | phase-rerun/46_connection_limit_startup_validation.log |
| 47_http_dsl_disabled | policy not disabled | http-disabled phase (http_security='disabled') | **PASS** | phase-rerun/47_http_dsl_disabled.log |
| 48_http_allow_all | expected unrestricted policy | http-allow-all phase (http_security='unrestricted') | **PASS** | phase-rerun/48_http_allow_all.log |
| 54_reconcile_orphans | orphan not reclaimed | reconcile phase (reconcile_interval=2, retention_days=0) | **PASS** | phase-rerun/54_reconcile_orphans.log |
| 66_new_transaction_launch_limit | 4 successful, 0 rejected | new-start-limit phase (max_new_transaction_starts=2, timeout=2) | **PASS** | phase-rerun/66_new_transaction_launch_limit.log |
| 67_host_guc | pg_durable.host not socket dir | host-guc phase (pg_durable.host=$PGDATA) | **PASS** | phase-rerun/67_host_guc.log |
| 69_http_allowed_domains | reload applied security change | http-custom-domains phase + per-phase auto.conf clear (first rerun failed on stale auto.conf left by my own phase runner — harness defect, not product; clean rerun passes) | **PASS** | phase-rerun/69_http_allowed_domains.log |
| 69_http_options | HTTP with options failed | belongs to **standard** phase (targets httpbingo.org; my phase mapping error in run 1) | **PASS** | phase-rerun/69_http_options.log |
| 70_http_allowed_domains_empty | (deny-all policy) | http-empty-domains phase (domains='') | **PASS** | phase-rerun/70_http_allowed_domains_empty.log |
| 73_endpoint_http | role "eh_raw_http" already exists | standard phase + DROP ROLE IF EXISTS for all eh_* roles (isolated roles) | **PASS** | phase-rerun/73_endpoint_http.log |
| 74_secret_bindings | allowlist rejected httpbingo.org | standard phase + allowlist incl. httpbingo.org + postgres_fdw present | **PASS** | phase-rerun/74_secret_bindings.log |
| 75_http_sink | extension "postgres_fdw" is not available | postgres_fdw contrib built from the same PG 17.6 source tree as dblink | **PASS** | phase-rerun/75_http_sink.log |
| 76_multi_database_reconcile | TEST SETUP ERROR: use reconcile phase | reconcile phase | **PASS** | phase-rerun/76_multi_database_reconcile.log |
| 78_multi_database_force_drop | TEST SETUP ERROR: force-drop phase | force-drop phase (max_user_connections=1, reconcile_interval=0) | **PASS** | phase-rerun/78_multi_database_force_drop.log |
| 79_multi_database_remote_origin | TEST SETUP ERROR: requires the force-drop phase | force-drop phase (loopback dblink origin) | **PASS** | phase-rerun/79_multi_database_remote_origin.log |
| 80_multi_database_http_origin | syntax error at or near ":" (`\getenv` placeholder reached the server — origin-mock env `PGDURABLE_TEST_HTTP_PORT` unset in run 1) | http-allow-all phase + local HTTPS origin mock (repo's http_origin_server.py, SSL_CERT_FILE exported before server start) | **PASS** | phase-rerun/80_multi_database_http_origin.log |
| 82_multi_database_ddl_cycle | TEST SETUP ERROR: force-drop phase | force-drop phase | **PASS** | phase-rerun/82_multi_database_ddl_cycle.log |
| 83_multi_database_same_oid | harness: `79_multi_database_remote_origin.sql: No such file or directory` — wrong SQL filename in my adapted runner; the log's only line, no server-side error (same no-marker shape as 00) | force-drop phase | **PASS** | phase-rerun/83_multi_database_same_oid.log |
| 84_multi_database_metadata_fence | TEST SETUP ERROR: force-drop phase | force-drop phase | **PASS** | phase-rerun/84_multi_database_metadata_fence.log |
| 85_multi_database_http_admission | syntax error at or near ":" (origin-mock env unset in run 1, same as 80) | http-allow-all phase + local origin mock | **PASS** | phase-rerun/85_multi_database_http_admission.log |
| 86_multi_database_untrusted_origin | TEST SETUP ERROR: requires force-drop phase | force-drop phase | **PASS** | phase-rerun/86_multi_database_untrusted_origin.log |
| 88_multi_database_maintenance_backlog | (150s timeout in run 1) | maintenance-backlog phase (reconcile_interval=60, retention_days=30) + 600s test timeout | **PASS** | phase-rerun/88_multi_database_maintenance_backlog.log |
| 95_start_limits_rollback_cleanup | quota still consumed | reconcile phase | **PASS** | phase-rerun/95_start_limits_rollback_cleanup.log |
| 96_start_limits_failed_metadata_cleanup | metadata deletion not attempted | reconcile phase | **PASS** | phase-rerun/96_start_limits_failed_metadata_cleanup.log |

## Totals

- First single-server run (record preserved in `e2e-results.txt`): 59 PASS / 29 non-PASS.
- Dedicated-phase reruns: **29 / 29 PASS**.
- Combined coverage under the repo's own phase model: **88 / 88**, executed locally without Docker,
  PostgreSQL 17.6 source build, pg_durable 0.2.10.

## Honest limitations

- The rerun adapted the repo's phase model locally; minor harness defects encountered and fixed along
  the way were mine (stale `postgresql.auto.conf`, missing role cleanup, one phase-mapping error for
  69_http_options) — each is recorded above with its cause.
- 88 needs a 600s window in the maintenance-backlog phase (reconcile_interval=60 by design).
- 46's playground setup fails under `max_duroxide_connections=1` by design; the target test passes.
- B-05 crash baseline and B-06 pgbench observations are retained unchanged in `crash-baseline-b05.txt`
  and `pgbench/`, including their stated sandbox-scale limitations.
- Downstream assertions are only claimed where the rerun actually reached them — every PASS above is
  a full run of the test file to completion.
