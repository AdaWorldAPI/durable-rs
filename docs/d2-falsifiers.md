# D2 falsifiers — EXO-551

Each falsifier is a cheap-to-run check that could kill the binding proposal.
A falsifier that passes does NOT prove correctness; it only fails the
hypothesis if violated. Sources: TLA configs (duroxide-pg docs/tla), duroxide
provider_validation, lance-graph@cf1f1a6.

| # | Hypothesis it protects | Falsifying experiment | Pass criterion |
|---|---|---|---|
| F1 | Native adapter satisfies the R1 Provider contract | Run all 22 provider_validation modules via a `ProviderFactory` impl over the adapter (in-process, duroxide `provider-test` feature) | 0 failures; no suite weakened |
| F2 | Atomic ack across history/queue/metadata | Crash (kill -9) the worker between the ack's H-append and Q-delete equivalents, under the TLA `LeaseReleaseRace` interleaving; restart | No double consumption, no lost ack; state matches TLA FIXED-release-race expected ("holds") |
| F3 | Stale-generation work is refused | Deliver an ack/renew with a superseded generation handle after a re-route or W0 advance (TLA `LeaseRedelivery` schedule) | Stale delivery refused, never applied; matches FIXED-redelivery expected ("holds") |
| F4 | Resident projection preserves replay semantics | For a fixed sealed version + admitted method, compare projection-merged read vs from-scratch history replay over the thought-git oracle fixtures | Bit-for-bit equal outputs (thought-git precedent: oracle is the reference) |
| F5 | Skew bound is explicit | Re-run renewal with injected clock skew beyond the declared MaxSkew | Binding must refuse/raise; TLA shows even FIXED violates NoExpiredRenewalAt{Check,Write} under strict clocks — a silent pass falsifies the binding's clock model |
| F6 | No exactly-once claim leaks into docs/API | Grep binding docs/code for exactly-once wording | Only at-least-once + idempotent disposition language (TLA MAIN violates ExactlyOnceConsumption by design) |
| F7 | Single-writer invariant holds under restart | Two writers racing the canonical cycle writer after crash recovery | One lands, other refused; no split state (mirrors "never a second writer") |
| F8 | SQL surface equivalence (blocked lane) | pg_durable e2e + regression on the binding once lane A is runnable | Explicit PASS/FAIL per scenario; until then SQL equivalence stays UNVERIFIED — no claim made |

Ordering: F1, F4, F6 are pure-software and runnable without the blocked lane;
F2, F3, F5, F7 need the binding prototype (D3 scope); F8 needs lane A.
