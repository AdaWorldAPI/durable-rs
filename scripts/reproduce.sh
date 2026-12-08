#!/usr/bin/env bash
# reproduce.sh — D-DUR-0/1 upstream baseline reproduction (EXO-549)
# Lane A2 (duroxide standalone, SQLite provider) — executable on any Linux with rustup.
# Lanes A (pg_durable) and A2b (duroxide-pg) require PostgreSQL/docker; see env-limits.txt.
set -euo pipefail

DX_SHA=93f522348dfe996d48293c735cae832c6968fabe

echo "== duroxide @$DX_SHA =="
git clone https://github.com/AdaWorldAPI/duroxide.git
cd duroxide
git checkout "$DX_SHA"
# duroxide ships no Cargo.lock; the generated lock from this run is archived
# in receipts/d0/duroxide-0.2.1.Cargo.lock.generated
cargo test --features sqlite,provider-test,test-hooks -- --test-threads=2 2>&1 | tee ../duroxide-test-full.log

echo "== Lane A: pg_durable (requires Docker or PG17+pgrx 0.16.1) =="
echo "git clone https://github.com/AdaWorldAPI/pg_durable && cd pg_durable && git checkout 52adbdf3b75d2c66bb826b4d11f0dfdea6eaab6f"
echo "./scripts/test-e2e-docker.sh --rebuild"
echo "./scripts/test-unit.sh"
echo "env PGHOST=localhost PGPORT=28817 PGUSER=postgres PGDATABASE=postgres python3 benchmarks/run.py --workload sql --clients 1 8 --transactions 50 --warmup 5 --repeat 3 --label release-sql"

echo "== Lane A2b: duroxide-pg (requires PostgreSQL, DATABASE_URL) =="
echo "git clone https://github.com/AdaWorldAPI/duroxide-pg && cd duroxide-pg && git checkout e54e7cdf62a38a0740c62e336207702777783635"
echo "export DATABASE_URL=postgres://postgres:postgres@localhost:5432/postgres"
echo "cargo test --test postgres_provider_test -- --test-threads=2"
