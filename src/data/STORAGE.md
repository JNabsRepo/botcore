# Portable storage adapter

What Core's project state store does today, what each profile requires, and
what is proved by which test. Nothing here claims support for a database,
filesystem or host that is not listed. Everything was tested with synthetic,
fictional data only. No production database, credential or network service
was used.

## One state, two profiles

A project's state is one JSON document (`bc.state/1` or `bc.project/1`). It
includes the evidence chain (`ledger`, `ledger_quarantine`, `ledger_copies`).
The selector in the workspace says which profile holds the committed
revision:

| Profile | Where | Durability | Writer exclusion |
|---|---|---|---|
| `local` (default) | `owner.redb` in the workspace (redb, one file) | every commit uses `Durability::Immediate` | one process holds `writer.lock` (an OS file lock). Other callers are forwarded to the holder's mailbox instead of opening the store |
| `postgres` (cargo feature `postgres`, off by default) | table `bc.revisions(name, digest, body)` in an owner-provisioned cluster | `synchronous_commit=on` and `fsync=on` are checked at connect, and the connection is refused otherwise | a lease row in `bc.leases` (epoch, holder, 30 s expiry), claimed and checked inside `SERIALIZABLE` transactions |

`data::store`, `data::committed` and `data::fetch` are the only paths that
move a revision, so the evidence chain needs no storage code of its own: it
moves as part of the state.

## PostgreSQL profile: requirements enforced in code

| Requirement | Where enforced | Refusal |
|---|---|---|
| Server 17.x or 18.x (`server_version_num` 170000 to 189999) | `Pg::connect` | `PROFILE_UNAVAILABLE` |
| Primary, not a standby (`pg_is_in_recovery() = false`) | `Pg::connect` | `PROFILE_UNAVAILABLE` |
| `fsync` and `synchronous_commit` on | `Pg::connect` | `PROFILE_UNAVAILABLE` |
| Unix socket only. Absolute path, no `..`, a real socket, socket and directory owned by the workspace owner, directory mode with no group or other bits | `Pg::socket` | `BINDING_REQUIRED` or `FORBIDDEN` |
| No TCP in production builds. The loopback transport exists only under `#[cfg(test)]`, only on ports 57117 and 57118, and only when `BC_PG_DISPOSABLE` names that port | `Pg::socket` | `PROFILE_UNAVAILABLE` |
| Writer role `bc_writer` is not superuser, cannot create databases or roles, cannot replicate, cannot bypass row security, and has no `UPDATE` or `DELETE` on `bc.revisions` | `writer` | `FORBIDDEN` |
| Statement timeout 1.5 s, lock timeout 1 s, idle-in-transaction timeout 2 s, socket read and write deadline 2 s | startup options and socket timeouts | `IO`, `BUSY` |
| Serialization conflicts retried at most 3 times (20, 40, 80 ms) | `retry` | `BUSY` |
| A lost `COMMIT` answer is never treated as success or failure | `commit` | `ACK_UNKNOWN` |
| Only `state` can live in PostgreSQL. Lake and backup targets stay on the filesystem | `bind` | `PROFILE_UNAVAILABLE` |
| Projects with cold history (`_history`) stay local | `migrate` | `PROFILE_UNAVAILABLE` |

Use a private local Unix socket on the supported server versions. Hosted
connections, standbys, connection poolers, other SQL databases, network
filesystems and concurrent writers fall outside the supported profile.

For a binding called `lab`, the owner places a private file at
`.data/postgres/lab` in the workspace. Its JSON fields are `database`
and `socket`, the full absolute path of the socket file. Only a local
server that can authenticate the restricted writer with no password
exchange works with this adapter. The owner's database administrator
provisions the schema separately. The test provisioning code is exclusively
for marked disposable databases. Never use the test authentication settings
for a shared cluster.

An API call keeps the writer lock until the database is closed and the
worker has retired its own readiness marker. It unlocks the file explicitly
so a concurrent fork waiting to exec cannot keep a completed writer's lock.
If the process dies before cleanup, the OS releases the lock when the last
descriptor closes. Never delete the lock file. A `BUSY` answer with
`retry: same` means this attempt stopped before the mailbox. Wait for the
writer and repeat the exact request under its original key. For an
uncertain earlier reply use `receipt.get` first.

## Moving a project between profiles

`storage.bind` registers a target while the project is stopped.
`storage.migrate` (planned) moves the committed revision:

1. The project must be `Stopped` with desired state `Stopped` (`BUSY` otherwise).
2. The pinned snapshot must be of the same generation and stopped. A snapshot taken while running, or one that is stale, is refused (`STALE_REV`).
3. The target's lease must be free (`DESTINATION_BUSY`). A second writer holding a live lease is refused, and so is a save under a lease it does not hold.
4. The revision is written to the target, read back byte for byte, and only then does the selector move. If the target is unreachable (`STORE_UNAVAILABLE`) or the commit answer is lost (`ACK_UNKNOWN`), the committed selector stays on the source.
5. The generation goes up by one. The old copy in the source profile can no longer be loaded as current.

Semantic equality across a round trip means: the same semantic root (the
portable projection without `generation`, `lake_head`, `snapshots` and
`storage`), the same per-field counts and the same evidence chain index
digest.

## Lost commit answers

A lost answer on the lease claim leaves an unknown holder. The project stays
fenced until the 30 s lease expires, and every retry in that window is
refused. This is safe (nothing is written twice) and observable (the error is
`ACK_UNKNOWN`). A lost answer on the revision write leaves exactly one
revision row: retries insert nothing (`ON CONFLICT DO NOTHING` on name and
digest), and the read-back confirms the body.

## Evidence chain in copies

Exports, backups and syncs carry the ledger. A record withdrawn from
`transfer` (or whose rights say `transfer:false`) leaves as a stub without its
body, and the manifest names the loss (`no-transfer-<id>`), so the copy is
`partial`. A restored project keeps the stubs, rebuilds every index from what
arrived, and declares the inherited omission again in its own copies. The
independent reader (`tools/lake_reader.rs`) refuses any manifest with
exclusions in `clear` mode, which is the baseline rule. It verifies whole
copies, including chain records next to the old observation, decision and
effect rows.

## Tests

| What | Test | Needs |
|---|---|---|
| Two-way embedded to PostgreSQL to embedded, active snapshot refused, unreachable store, lost claim answer, lost revision answer, second writer refused, semantic root, counts and chain index equal, withdrawal kept | `data::postgres::tests::disposable_two_way_portability` (ignored by default) | a disposable cluster, see below |
| Baseline round trip | `data::postgres::tests::disposable_postgres_roundtrip` (ignored by default) | a fresh disposable cluster (it asserts the schema is absent) |
| Chain survives export, restore and index rebuild | `data::chain_tests::tombstones_invalidations_and_omissions_survive_export_restore_and_index_rebuild` | nothing |
| Wire, reader and inactive restore | `tests/data_lake.rs` | nothing |

### Disposable cluster recipe

Use PostgreSQL 17 or 18 as the current non-root user. Choose port 57117 or
57118 for a fresh cluster. The tests check a marker before writing to the
database. Keep the socket directory on a private filesystem and use a short
absolute path. In this recipe the server listens exclusively on that socket.

```bash
set -eu
umask 077
export BC_PG_DISPOSABLE=57117
ROOT=$(mktemp -d)
export BC_PG_SOCKET_DIR="$ROOT/socket"
mkdir "$BC_PG_SOCKET_DIR"
DATA="$ROOT/data"
"$PGBIN/initdb" -D "$DATA" -U agent --auth=trust --locale=C -E UTF8
printf 'botcore-synthetic-%s' "$BC_PG_DISPOSABLE" > "$DATA/botcore.disposable"
"$PGBIN/pg_ctl" -D "$DATA" -l "$ROOT/server.log" \
  -o "-p $BC_PG_DISPOSABLE -k $BC_PG_SOCKET_DIR -c listen_addresses=''" -w start
trap '"$PGBIN/pg_ctl" -D "$DATA" -m fast -w stop' EXIT
cargo test --frozen --features postgres --lib -- --ignored --exact \
  data::postgres::tests::disposable_postgres_roundtrip \
  data::postgres::tests::disposable_two_way_portability --test-threads=1 --nocapture
```

These tests assert the actual transport and server port from the connection.
The legacy loopback tests require a separate disposable cluster listening on
127.0.0.1 and `BC_PG_SOCKET_DIR` unset. Production code always uses the
socket path.
