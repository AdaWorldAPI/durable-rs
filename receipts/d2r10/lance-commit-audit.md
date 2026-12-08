# Lance 15 commit / concurrency audit (read-only)

Paths are relative to `/root/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.
The retry and rebase loop is not in `lance-15.0.0`. It lives in **`lance-table-runtime-15.0.0`**. `lance-15.0.0/src/io/commit.rs:39`: `use lance_table_runtime::commit as runtime;`
Grades: **IN SOURCE** (read at file:line) or **INFERRED**.

## 0. Why both appends committed (v2 and v3, both with read_version 1)
IN SOURCE. Two mechanisms do this, and both work as designed:
1. **Publication is put-if-not-exists on `_versions/N+1`.** Only one writer can create v2. The loser gets `CommitError::CommitConflict`.
2. **The loser does not fail. It rebases.** The loop in `lance-table-runtime/src/commit/transaction.rs` tries again, up to `max(num_retries,1)` times (`:370-373`, default `num_retries: 20`, `lance-table/src/io/commit.rs:1835`). On each try it re-reads the intervening transactions and runs `rebase.check_txn(...)` (`:491`). It then sets `target_version = dataset.manifest.version + 1` (`:542`). In `check_append_txn`, Append against Append is compatible:
   `conflict_resolver/check.rs:610-621`: `Operation::Append { .. } | Operation::Rewrite { .. } | ... | Operation::UpdateConfig { .. } ... => Ok(()),`
   So the second append lands at v3. Its `read_version` stays 1, and v2 is folded in by the rebase.

## 1. CommitHandler and its implementations (lance-table-15.0.0/src/io/commit.rs)
- Trait at `:929`. The contract on `commit` (`:1055-1056`): "should return an [CommitError::CommitConflict] if another transaction has already been committed to the path." IN SOURCE.
- **ConditionalPutCommitHandler** (`:1707`). This is the default for local filesystems on non-Windows hosts and for s3, gs, az, memory, oss and others. It writes the manifest with `mode: object_store::PutMode::Create,` (`:1745`) and maps `AlreadyExists | Precondition => CommitConflict` (`:1751`). IN SOURCE.
- **RenameCommitHandler** (`:1635`). This is the local handler on Windows (`:1255-1257`). It stages the manifest at a temporary path, then calls `object_store.rename_if_not_exists(&tmp_path, &path)` (`:1662`). `AlreadyExists` maps to `CommitConflict`. IN SOURCE.
- **Factory** `commit_handler_from_url` (`:1248`):
  - `"file" | "file-object-store" => Ok(local_handler)` (`:1271`)
  - `"s3" | "gs" | "az" | "abfss" | "memory" | ...` → ConditionalPut
  - `"cos"` → TencentCos
  - `"s3+ddb"` → External (feature `dynamodb`)
  - Any other scheme: `_ => Ok(Arc::new(ConditionalPutCommitHandler))` (`:1347`)

  The comment says unknown schemes prefer conflict-safe put-if-not-exists "over `UnsafeCommitHandler`". IN SOURCE.
- **UnsafeCommitHandler** (`:1394`). It is not a default. It warns: "Using unsafe commit handler. Concurrent writes may result in data loss." (`:1417`). IN SOURCE.
- **Blanket `impl<T: CommitLock> CommitHandler`** (~`:1527`). It takes a user-supplied lock, calls `stat(path)`, and returns `CommitConflict` if the manifest already exists, then writes. It is only as safe as the lock the caller supplies. IN SOURCE.
- **TencentCosCommitHandler** (`:1787`). It refuses to commit: "COS does not reliably enforce put-if-not-exists after bucket versioning has ever been enabled". IN SOURCE.
- **ExternalManifestCommitHandler** (`commit/external_manifest.rs:714`). The commit goes through an external store; `s3+ddb` builds a DynamoDB store (`build_dynamodb_external_store` at `commit.rs:1217`). That store is an external coordination service, so it is out of scope here.
  - It also implements `commit_after(predecessor)` (`:1075`): "Commit only if `predecessor` is still the manifest at its version ... otherwise Error::PrerequisiteFailed" (trait doc, `commit.rs:1094-1096`).
  - This is a true compare-and-set on the predecessor, but only when `external_manifest_store.supports_predecessor_condition()` is true. The default is `false` (`external_manifest.rs:291`).
  - INFERRED from a grep of `lance-15.0.0/src` excluding tests: no production caller of `.commit_after` was found, so `Dataset` and `CommitBuilder` never select this path. This was not exhaustively read.
- **Which object stores are actually atomic** (object_store-0.14.2):
  - Local: `PutMode::Create => finish_staged_hard_link(...)` (`local.rs:434-435`). `hard_link` fails with `ErrorKind::AlreadyExists => Err(Error::AlreadyExists` (`local.rs:1006-1008`). That is atomic on POSIX filesystems. IN SOURCE.
  - S3: `S3ConditionalPut` defaults to `#[default] ETagMatch` (`aws/precondition.rs:127-128`), which sends `If-None-Match: *`. `(PutMode::Create, S3ConditionalPut::Disabled) => Err(Error::NotImplemented` (`aws/mod.rs:255`). IN SOURCE.
  - That AWS S3, R2 and MinIO honour `If-None-Match` server-side is INFERRED (external fact).
  - lance-io `put_if_absent` (`lance-io/src/object_store.rs:1655`): on local stores it puts to a staging path and calls `rename_if_not_exists` (`:1668-1672`); elsewhere it uses `put_opts(.. mode: PutMode::Create ..)` (`:1684-1692`, `mode: PutMode::Create` at `:1689`); for `cos` it returns `NotSupported` (`:1660`). IN SOURCE.

## 2. Conflict detection and rebase
Entry point: `TransactionRebase::check_txn` (`lance-table-runtime/src/commit/conflict_resolver/check.rs:11`), called once per intervening transaction (`transaction.rs:483-491`). Any `Err` from it propagates immediately with `?`, without the in-loop retry. Only a manifest-level `CommitConflict` loops. IN SOURCE.

There are two error kinds (`conflict_resolver.rs:302-322`):
- `retryable_conflict_err` → `Error::RetryableCommitConflict` ("...preempted... Please retry.")
- `incompatible_conflict_err` → `Error::IncompatibleTransaction`

IN SOURCE.

| ours \ theirs (intervening) | verdict | evidence |
|---|---|---|
| Append vs Append | **compatible: rebases and commits at the next version** | check.rs:610 `Operation::Append { .. }` in the `=> Ok(())` arm |
| Append vs Overwrite / Restore / UpdateMemWalState | incompatible | check.rs:590-594 `Operation::Overwrite { .. } \| Operation::Restore { .. } \| Operation::UpdateMemWalState { .. } => Err(self.incompatible_conflict_err(..))` |
| Append vs Merge that drops or retypes a staged field | retryable | check.rs:595-606 |
| Append vs UpdateConfig / CreateIndex / Delete / Update | compatible | check.rs:610-621 |
| Overwrite vs Overwrite | retryable (incompatible if upsert keys collide) | check.rs:529-540 (comment at :536) "Concurrent overwrites are retryable" |
| Overwrite vs Append | compatible | check.rs:555-567 `=> Ok(())` |
| UpdateConfig vs UpdateConfig, **same key** | **incompatible** | check.rs:1132-1145 (modifies_same_metadata at :1141) `upsert_key_conflict(..) \|\| modifies_same_metadata(..) => Err(self.incompatible_conflict_err(..))`. Key-set overlap: lance-table `transaction/conflicts.rs:994-1006`. Per-key metadata maps: `:934ff` (a `replace` conflicts with anything) |
| UpdateConfig vs UpdateConfig, different keys | compatible | same branch, `Ok(())` |
| UpdateConfig vs Append | compatible | check.rs:1148-1161 |
| Delete vs Append | compatible | check.rs:156-165 |
| Update vs Append | compatible, unless ours carries a primary-key `inserted_rows_filter` (then retryable) | check.rs:412-419 |
| CreateIndex vs Append | compatible | check/create_index.rs:24-29 |

Caveat (INFERRED from the loop structure at `transaction.rs:420-491`): every check covers only the window `(read_version, latest]`. A writer that reads after the first writer has committed sees no conflict at all. So these checks detect overlapping concurrent writers. They do not test whether a key or row is already present.

## 3. Retries and an "exactly on version N" commit
- `CommitBuilder::with_max_retries` sets `commit_config.num_retries` (runtime `builder.rs:308-309`; lance wrapper `dataset/write/commit.rs:204`). IN SOURCE.
- **Retries = 0 does not mean "fail on conflict".** `num_attempts = ... std::cmp::max(commit_config.num_retries, 1)` (`transaction.rs:372`). The single attempt still reads the intervening transactions and rebases before it publishes (`:420-491`).
  - So a stale Append with 0 retries still commits on top of the intervening appends.
  - It fails only if another writer wins the put race during that same attempt. Then `CommitConflict` breaks the loop at `:782-785`.

  IN SOURCE.
- Special case: an Overwrite with `num_retries == 0` is a "strict overwrite" that skips rebase (`:333-336`). IN SOURCE.
- **Expected version exists, but it is crate-private.** `CommitTransactionOptions.expected_latest_version` (`transaction.rs:237`, `with_expected_latest_version` `:279`):
  - It forces `num_attempts = 1` (`:370-371`).
  - It requires `expected == read_version` (`:323-330`).
  - Before building the manifest it checks `latest_manifest.version != expected_version → Error::retryable_commit_conflict_source` (`:398-409`).
  - Publication is then put-if-not-exists on `expected+1`, so a racer that lands between the check and the put makes the put fail.

  In `lance`, `CommitTransactionOptions` is re-exported as `pub(crate)` (`lance/src/io/commit.rs:47`). Only these reach it:
  - `Dataset::restore_from` (`dataset.rs:1222`)
  - `UpdateFieldMetadataBuilder::with_expected_latest_version` (`metadata.rs:205`)

  `CommitBuilder` does not expose it (grep of `with_expected_latest_version` in `lance-15.0.0/src` found only these two). IN SOURCE.

  The runtime type itself is `pub` (`pub struct`/`pub fn`, `transaction.rs:230,279`). Whether `lance_table_runtime::commit::commit_transaction` is reachable from outside the crate is NOT verified.

## 4. Tags and branches (lance-table-runtime/src/refs.rs)
- `Tags::create` (`:241`) calls `put_ref_if_absent` (`:153-171`), which calls `object_store.put_if_absent(path, ..)`. That is a staging write plus `rename_if_not_exists` on local stores, and `PutMode::Create` elsewhere (see §1). IN SOURCE.
- If the tag exists, it maps `AlreadyExists | Precondition => Error::RefConflict { message: "tag {} already exists" }` (`:164-166`, `:255`). IN SOURCE.
- `Tags::update` (`:275`) checks `exists` and then does a plain `put` (`:290-296`). That is **not** conditional. `Tags::delete` (`:260`) checks `exists` and then deletes. Also not conditional. IN SOURCE.
- Tag names may contain only alphanumerics, `.`, `-` and `_`, and may not start or end with `.` (`check_valid_tag` `:1623-1648`). A logical id must be encoded to fit. IN SOURCE.
- The tag must reference an existing version: `build_tag_content_by_ref` resolves the manifest location (`:353-358`). IN SOURCE.
- `Branches::create` (`:476`) uses the same `put_ref_if_absent`, with "branch {} already exists" (`:537-541`). IN SOURCE.
- Existing test: `dataset/tests/dataset_versioning.rs:929 test_concurrent_tag_creation_conflict` (32 racers, one name "race"). IN SOURCE.
- **Verdict:** `tags().create(id, version)` is a real once-only claim on a name. It is atomic create-if-absent on local filesystems and on stores with conditional put. INFERRED:
  - The claim is a separate object from the data commit, so it is not atomic with the Append.
  - Order "append, then tag": the losing append is still published in `latest`. Only the tag is authoritative.
  - Order "tag(read_version), then append": a crash between the two leaves a claim with no frame.
  - Either way, readers must resolve "authoritative" through the tag, not through `latest`.

## 5. Conditional writes to UpdateConfig and metadata
- A plain `update_config` or `update_metadata` gives **concurrent-window conflict only** (§2). A same-key collision inside overlapping windows returns `IncompatibleTransaction`. Test: `io/commit/tests.rs:1532 test_bad_concurrent_config_writes`, comment "same key, a `CommitConflict` should be returned". A sequential second writer overwrites silently. IN SOURCE (loop) plus INFERRED (the consequence).
- There is no "fail if the key is present" mode. INFERRED: no such flag was seen in the `UpdateConfig` handling read in `check.rs` and `conflicts.rs`.
- Field metadata has a version fence: `with_expected_latest_version` (`metadata.rs:188-207`). Its doc says the commit "gets one attempt at `expected_latest_version + 1` and fails on any intervening manifest". The failure is `RetryableCommitConflict` (test `metadata.rs:486-519`). This is a whole-table version CAS, not a per-key one. IN SOURCE.

## 6. Native append idempotency — the primitive that matches this need
IN SOURCE:
- `CommitBuilder::with_append_idempotency_property(property)`. Runtime `builder.rs:397`. It is public in lance: `dataset/write/commit.rs:295`.
- It requires a non-detached `Operation::Append` with `read_version != 0`, and a nonempty `transaction_properties[property]`. Otherwise it returns `InvalidInput` (`builder.rs:538-560`).
- **Match rule:** any committed `Operation::Append` in the window whose `transaction_properties[property] == value` (`conflict_resolver.rs:42-68`).
- **Enforcement inside the rebase window:** `if let Some(version) = key.committed_version(&other_transactions) { ... return Err(Error::append_already_committed(version)); }` (`transaction.rs:444-448`). The window is read from storage, not the session cache (`TransactionReadSource::Storage`, `:414-418`).
- A gap in the history gives a hard conflict: "Cannot check append idempotency because the transaction history is missing" (`:449-455`).
- **When the put race is lost:** `verify_commit_outcome(..., keyed_append)` yields `duplicate_append`, which returns `Error::append_already_committed(target_version)` even with 0 retries (`transaction.rs:740-778`).
- **Contract from the doc** (`builder.rs:377-392`):
  - "Use the same property name, value and original `read_version` on every submission of a logical append."
  - "The first append wins even when the staged fragments differ."
  - "Every writer submitting the logical append concurrently must use the option."
- **Limit (INFERRED from `committed_version` scanning only `other_transactions`):** dedup covers only versions after the submitter's `read_version`.
  - Two writers that both read v1 are refused correctly: the second sees v2.
  - A writer that read v2 (after the winner committed at v2) does not see v2 and would append again.

  So `read_version` must be pinned per logical id, for example the version the cycle was planned from. Alternatively, the writer must also scan history back to the cycle's origin.
- Tests in `lance-15.0.0/src/io/commit/tests.rs`:
  - `:1774 test_append_idempotency_concurrent`. Same key: one `Ok` at v2, and the other gets `append_already_committed_version() == Some(2)`, "Append already committed at version 2". Distinct keys: versions `[2, 3]`.
  - `:1845 ..._replay_after_lost_acknowledgment`
  - `:1893 ..._after_recreate_at_same_uri`
  - `:1964 ..._requires_a_key`
  - `:1986 ..._refuses_missing_history` (`CommitConflict { version: 3 }` "missing at versions [2]")

## 7. Other concurrency tests (names IN SOURCE)
- `lance/src/io/commit/tests.rs`:
  - `:1348 test_concurrent_writes` ("concurrent appends - all should succeed")
  - `:1472 test_good_concurrent_config_writes`
  - `:1532 test_bad_concurrent_config_writes`
  - `:1103 test_concurrent_create_index`
  - `:2021 test_commit_succeeds_when_conflict_is_own_commit`
  - `:2307 test_create_dataset_succeeds_when_conflict_is_own_commit`
- `lance-table-runtime/src/commit/tests.rs`:
  - `:99 standalone_append_rebases_and_retries_manifest_conflict`
  - `:146 standalone_conflicting_overwrite_leaves_winner`
- `lance/src/dataset/tests/dataset_transactions.rs`:
  - `:1483 test_restore_from_rejects_a_concurrent_commit`
  - `:1977 test_append_conflicts_with_concurrent_schema_change`
  - `:2098 test_append_allows_compatible_concurrent_schema_change`
  - `:4067 test_tightening_conflicts_with_a_concurrent_append_in_either_order`
- `lance/src/dataset/metadata.rs`:
  - `:488 field_metadata_append_before_commit_respects_expected_version`
  - `:411 ..._commits_when_current`
  - `:444 ..._rejects_restore_race`
- `lance/src/dataset/tests/dataset_versioning.rs:929 test_concurrent_tag_creation_conflict`

## 8. Verdict
| candidate primitive | compare-and-set on a logical id? | evidence |
|---|---|---|
| Plain Append, any `max_retries` (including 0) | **NO** | Append vs Append is `Ok(())` and rebases (check.rs:610-621); `max(num_retries,1)` (transaction.rs:372) |
| Manifest put-if-not-exists | NO for a logical id (it is a CAS on the version number, which the rebase hides) | commit.rs:1745 / :1662 |
| **`with_append_idempotency_property("<prop>")` + `transaction_properties[<prop>] = logical_id`** | **YES within the window, CONDITIONAL**: the store needs atomic create (local or S3-style conditional put; not COS); every writer must use the option; `read_version` must be pinned to the logical id's origin; history must not be cleaned up | transaction.rs:444-449, 740-778; builder.rs:377-397; test `test_append_idempotency_concurrent` |
| `tags().create(encoded_id, version)` | **YES as a name claim, CONDITIONAL on the store** (put_if_absent); not atomic with the data append, so a two-step protocol is needed | refs.rs:153-171, :241-258; `test_concurrent_tag_creation_conflict` |
| `tags().update` / `delete` | NO (exists-check then plain put/delete) | refs.rs:275-296, :260-272 |
| `branches().create(name, ..)` | YES as a name claim, CONDITIONAL (same `put_ref_if_absent`) | refs.rs:537-541 |
| `update_config` / `update_metadata` with the same key | NO (detects only an overlapping concurrent window → `IncompatibleTransaction`; a sequential writer overwrites) | check.rs:1132-1145 (modifies_same_metadata at :1141) |
| `expected_latest_version` (whole-table version fence) | YES as a table-version CAS, but not reachable for an Append through the public `CommitBuilder` in lance 15 (only `restore_from` and field metadata) | transaction.rs:322-409; lance io/commit.rs:47 `pub(crate)` |
| External manifest `commit_after(predecessor)` | YES, but it needs an external store with `supports_predecessor_condition` (DynamoDB or similar), so it is excluded. No production caller found (INFERRED) | external_manifest.rs:1075-1130 |
| `UnsafeCommitHandler` / `CommitLock` | NO / only as good as an external lock | commit.rs:1394, ~1527 |

**Recommendation (INFERRED):**
- Use append idempotency with `property = "cycle_id"` (or similar), and a read_version pinned per cycle, for example the version recorded when the cycle was opened.
- A loser then gets `Error::append_already_committed(v)` and nothing is published. With the stale-read test from §0, the second process would fail instead of landing v3.
- If a frame must also be discoverable or authoritative by name, add `tags().create(encode(cycle_id), v)` after the commit as the publication pointer, and have readers resolve through the tag.
