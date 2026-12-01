# Progress

Working log of what is done and what is next, newest first. The roadmap
and the rules are in CLAUDE.md; this file is the state between sessions.

## Release 0.2.4

### Done

- **Version 0.2.4** (was 0.2.3): editor quality only — renaming a method
  now renames its whole interface family (`lsp/src/family.rs`: the
  interface method, its implementations, the interfaces they satisfy and
  the types promoting it; shared with change signature), and the VS Code
  client asks for push diagnostics, so the Problems panel covers every
  file of the project, opened or not. Published by
  `gh workflow run release.yml -f tag=v0.2.4 -f dry_run=false`; the
  `toolchain-inputs` layers stay current (`external=dde6ff3c`,
  `runtime=3fc86d2b`): nothing they are keyed on changed since 0.2.3.
- **Site** (`zell-lang/zell-site`): the `editors` page is out of draft —
  install instructions for the VS Code extension and the IDEA plugin,
  and what the server does.

### Next

1. The 2026-11-29 list continues: package remotes (`mediator`, `cron`
   tags), `orders-service` on git dependencies, web leftovers,
   template/migrate, #21, Windows issues, #19.

## Release 0.2.3

### Done

- **Version 0.2.3** (was 0.2.2): unblocks the package CIs (`otel` needs
  `diag.Snapshot`, which 0.2.2 lacks), ships gRPC end to end (the
  `zell grpc` subcommand, HTTP trailers, deadlines, streamed request
  bodies, `ReturnEarly`), the packages `kafka`/`redis`/`s3`/`blob` removed
  from the stdlib, the Windows runtime fixes (SQLite bound at run time,
  `O_APPEND` truncation, one `println` lock) and the LSP duplicate
  declarations of opened dependency files. Published by
  `gh workflow run release.yml -f tag=v0.2.3 -f dry_run=false` with the
  `toolchain-inputs` layers already current (`external=dde6ff3c`,
  `runtime=3fc86d2b`), so no `inputs.yml` re-run.
- **`docs/EXAMPLES.md`**: `example-grpc` added to the showcase
  repositories; CLAUDE.md's status names the gRPC milestone.

### Next

1. The 2026-11-29 list continues: package remotes (`mediator`, `cron`
   tags), `orders-service` on git dependencies, web leftovers,
   template/migrate, #21, Windows issues, #19.

## After 2026-11-29

### Done

- **LSP: no duplicate declarations for dependency sources**:
  `add_dependencies` built the package directory as
  `root.join(".zell/deps").join("<module>@<version>")`, so a module path
  with `/` kept those separators in the session key
  (`...\.zell/deps\example.com/dep@v1.0.0\src\...`), while the same file
  opened from a URI was keyed with the native one
  (`...\.zell\deps\example.com\dep@v1.0.0\...`). The file entered the
  analysis twice: every declaration of an opened dependency was reported as
  a duplicate and types from the two copies failed to unify
  (`cannot use *Server as *Server`). The directory is now pushed component
  by component; `dependency_sources_have_no_diagnostics` opens a dependency
  file and asserts nothing is published for it (read-only libraries get no
  diagnostics at all, per the publish path).
- **`grpc-gen`** (in the grpc repository, step 5 of `grpcpla.md`): a
  proto3 reader and Zell emitter written in Zell — messages (scalars,
  repeated, maps, message fields), enums with sequential values, services
  with unary and the three streaming shapes → structs with
  `@protobuf.Proto`, a client per service and a `Register` function;
  `scripts/check-gen.sh` generates the stubs of `interop/echo.proto` and
  type-checks them against the package ("generated stubs compile"); tests
  2/2 (golden output and the diagnostics of what is unsupported). Local
  commit `d475d9f`. **`zell grpc`** in the compiler followed (`16f564d`):
  the same generator natively with import resolution (`-I` paths,
  `pkg.Type` qualification, protoc-style outputs for the positional
  inputs); grpc-gen stays the reference both mirror in golden tests. Not
  yet: oneof, nested declarations, non-sequential enums, proto2. Gotcha:
  a package's sources must live under `src/` (the
  package manager compiles `src/**/*.zl`; files next to the entry are not
  picked up by a build).
- **Streamed request bodies in the `net.http` client** (gRPC step 4
  groundwork): `ClientRequest.BodyStream(io.AsyncReader)` — on HTTP/2 the
  chunks leave as DATA frames as they are produced (`h2pumpBody`), the
  HEADERS go without END_STREAM and without a content-length, and the
  response is read while the request is still going out. Such a request is
  not retried or redirected (a stream cannot be replayed); HTTP/1.1
  refuses it with a clear error. `tests/spec/stdlib/http_request_stream.zl`
  proves interleaving by timing (the first echo arrives while the body
  pump is still sleeping before the next chunk) and the h1 refusal, leak
  checked. `ClientRequest.ReturnEarly()` (`3e20602`) returns from
  `Client.Stream` before the response headers — the first read waits for
  them — and the spec test adds a server that answers only at the end of
  the request body.
- **`grpc` package** (own repository `zell-lang/grpc`, step 3 of
  `grpcpla.md`): unary calls over HTTP/2 (h2c and TLS) — typed
  `Handle<Q, R>(service, method, handler)` on the server and
  `NewClient`/`Call<Q, R>` on the client, 5-byte protobuf frames,
  `grpc-status`/`grpc-message` in trailers (percent-encoded text only),
  statuses as errors (`grpc.NotFound` & co, `CodeOf`, `errors.As`),
  `CallOptions{TimeoutMS, Metadata}` with `Grpc-Timeout` driving the
  `net.http` deadline, `grpc.health.v1.Health/Check` on every server;
  **server and client streaming** (`Server.Stream` with `Stream.Send`,
  `Client.OpenStream` + `ClientStream.Recv`; `Server.StreamIn` with
  `RecvStream.Recv` — incremental through `Request.Reader` under
  `StreamBodies`, buffered otherwise — and `Client.OpenSend` +
  `Send` + `CloseAndRecv` — the client streams through a channel-backed
  pipe, so `Send` waits while it is full; a streamed body is now read by
  unary and
  server-streaming calls too, which used to see an empty `Body` under
  `StreamBodies`; **bidi on the server** — `Server.Bidi` with a
  `*RecvStream<Q>` and a `*Stream<R>` together; **bidi on the client** —
  `Client.OpenBidi` with `Send`/`Recv`/`CloseSend` over a channel-backed
  streamed body and `ReturnEarly`, frame reading shared through
  `frameStream` — an async function cannot take interior pointers, so the
  frame state lives in its own object; **gzip replies** — `Server.UseGzip()`
  with compressed frames on the wire, decompressed by the client; **server
  reflection** — descriptors from the `@Proto` metadata, grpcurl without a
  .proto). Tests 12/12 and **interop in both
  directions**: grpcurl 8/8 with reflection, a call without a .proto
  included (`scripts/interop.sh` — grpcurl is grpc-go
  underneath) and our client against a grpc-go server for all four shapes
  (`scripts/interop-go.sh`, `interop/go`, a hand-coded codec — no protoc
  here). Local commits `42c1e46`, `adcb870`, `b88bded`, `4afe46f`,
  `9580249`, `a2ab01b`, `6d1afd4`, `a323328`, `e8dd3b4` (and protobuf
  `2cf2538`, v1.1.0 — the `Number`/`WireType`/`Always` accessors); steps
  3–4 of the plan are complete; the repositories are to be pushed by
  hand.
- **`protobuf` package** (own repository `zell-lang/protobuf`, step 2 of
  `grpcpla.md`; the user's decision: a package, so it updates apart from
  the stdlib): `@Proto(n, type, always)` field tags, `Encode<T>`/
  `Decode<T>` through compile-time reflection — varint/zigzag/fixed,
  length-delimited strings, bytes, nested messages, repeated (packed
  accepted on decode), `map[K: Comparable]V`, enums on encode, unknown
  fields skipped, proto3 zero omission. Golden tests from the wire spec
  (4/4). Not yet: enum decode, `Timestamp`/`Duration`, `oneof`.
  Local commits `631943d`, `2cf2538` (the accessors of `@Proto`, tag
  `v1.1.0`, needed by the gRPC reflection); `v1.0.0` is on GitHub,
  `v1.1.0` is to be pushed.
- **Request deadlines and cancellation in `net.http`** (step 1 of
  `grpcpla.md`): `Grpc-Timeout` sets `Request.Deadline` on HTTP/1.1 and
  HTTP/2; the handler runs in a cancellable scope, the deadline races it
  and the server answers `504` after a 1 s grace; `Request.Done()` and
  `Cancelled()` let a handler react; an HTTP/2 `RST_STREAM` from the client
  cancels the handler too (a streamed handler's write fails). The plain h1
  path (no deadline) is unchanged — no scope, no timer.
  `tests/spec/stdlib/http_deadline.zl` covers h1, h2 and the reset.
  Not done: a client cancelling its own in-flight call (the gRPC client
  will cancel via `BodyReader.Close`, which already sends `RST_STREAM`).
- **HTTP trailers in `net.http`** (the first stdlib step toward gRPC):
  `Response.Trailers` + `SetTrailer`/`Trailer`, sent by the server after
  the body on HTTP/2 (a trailing HEADERS with END_STREAM instead of
  END_STREAM on DATA, all three body paths) and on chunked HTTP/1.1 (the
  names go in a `Trailer` header when set before the body; a
  Content-Length or SendFile body cannot carry them), received by the
  client (h2 trailing HEADERS, required to end the stream; h1 chunked
  trailer section) into the response map as the body is read to its end.
  Covered by `examples/http_server.zl` with an h2c server and client
  (h1 streamed, h1 with Content-Length refused, h2 streamed and plain).
- **`diag.Snapshot()`** (`compiler/src/sema/stdlib_src/diag.zl`,
  `std/diag/diag.zl`): a structured copy of the metric registry
  (`MetricFamily`/`MetricSample`: name, help, kind, label names, histogram
  bounds, series) for exporters; `PrometheusText` stays the text form.
- **Three new packages** (sources, tests, README and CI each; git repos
  initialised and committed, not yet on GitHub):
  - `mediator` — CQRS in the MediatR style: `Send<Q, R>` with pipeline
    behaviors (`Ctx` shares values, the last registered is outermost),
    `Publish<N>` notifications, handlers keyed by request -> response
    type; 3/3 tests.
  - `cron` — five fields, aliases, `@every`; `Schedule.Next` in UTC, one
    task per job (a run never overlaps itself), `Stop` waits for running
    jobs; 4/4 tests (next-run table, parse errors, live scheduler).
  - `otel` — OpenTelemetry on top of `diag`: OTLP/HTTP JSON for
    `/v1/traces` (the diag exporter, batched) and `/v1/metrics`
    (`diag.Snapshot()` as sum/gauge/histogram every interval), while
    `diag.PrometheusText` keeps serving `/metrics`; 3/3 tests over
    `net.http.test` (JSON shape and a real collector).
- **orders-service** (`C:\Users\dvislobokov\src\orders`, repo committed,
  not yet on GitHub): showcase REST service — minimal API + 4 controllers,
  CQRS writes with timing/log/audit behaviors, reads with `Join`,
  `GroupBy`+`Sum`, a CTE (`ctx.Raw<T>`), two-statement paged list; audit
  events to Kafka (or an in-process bus) and a worker that writes
  `audit_events` and `daily_stats`; `/health/live` + `/health/ready`
  (db + worker); Prometheus and OTLP at once; human console + JSON file
  logs; HS256 bearer tokens with roles (`admin` for reports/audit); cron
  (expire unpaid, nightly snapshot, bus heartbeat); OpenAPI 3.1 +
  Swagger. e2e 3/3, live smoke: token -> 201 order -> 200 pay -> CTE
  report -> metrics/OpenAPI, logs in both sinks.

### Next

1. **Create the GitHub repos** (the agent's `gh repo create`, `git tag`
   and `git push` are blocked by the auto-mode classifier; run by hand):
   `zell-lang/mediator` and `zell-lang/cron` exist (main pushed), their
   `v1.0.0` tags are still local (`git push origin v1.0.0`); `otel` and
   `orders-service` have no remote yet
   (`gh repo create zell-lang/<name> --public --source=<dir> --remote=origin --push`).
   Then switch the orders `zell.toml` from `path` to git dependencies
   (`^1.0`) and build once from a clean `.zell/deps`.
2. **Release after 0.2.2** for the package CI: `otel` needs
   `diag.Snapshot`, which is not in the 0.2.2 stdlib (cron and mediator
   build on it already). `gh workflow run inputs.yml`, then
   `release.yml -f tag=vX.Y.Z -f dry_run=false`.
3. The rest of the 2026-11-29 list (web leftovers, template/migrate,
   #21, Windows issues, #19).

## 2026-11-29

### Done

- **Packages out of the stdlib** (each with its tests, the stdlib copy
  removed): `kafka`, `redis`, `s3`, `blob`, `orm` (new repo; was `data`),
  `postgres` (driver + the ORM's PostgreSQL dialect), `sqlite` (the ORM's
  SQLite dialect; the driver stays `database.sqlite`). `database.sql`
  stays in the stdlib (user decision). Package attributes are capitalised
  (`@Table`, `@Migration`, ...; `orm.ColumnSpec`), ORM messages start with
  `orm:`, `ctx.Notify/Listen` are `postgres.Notify/Subscribe`.
  example-web-service uses web + orm + sqlite from git.
- **Stdlib for packages**: `task.Event`, `task.SpinLock` (instead of the
  runtime's private waker / spin lock), `database.sql.DB.DSN()`;
  `runtime/src/std_infra.c` is gone; roots `cloud` and `data` left
  `STD_ROOTS`.
- **Package manager / CLI**: own tests are compiled only with
  dev-dependencies (`zell build` leaves them out, `zell check` loads
  them); a git module equal to a local package (member or path
  dependency) resolves to it (dev-dependency cycles, `replace`-like
  overrides); `zell data` builds packages with their dependencies,
  migrations in `src/migrations`.
- **zell-lsp** (for the IDEA plugin, f0150a0): attribute value completion,
  `import ` completion, import quick fixes for project namespaces; std
  lowercase members stay visible (DESIGN.md rule).
- #12 finished (t.Must call sites); #21 opened (package global init order:
  orm creates its registries lazily meanwhile).

### Next

1. **Release 0.2.2**: the package CIs install the latest release, which
   lacks the features above. `gh workflow run inputs.yml` first (LLVM 23
   prebuilt keys), then `release.yml -f tag=v0.2.2 -f dry_run=false`.
2. **web leftovers**: old `tests/spec/web` as package tests,
   `MapControllers<A, B, ...>`, minimal API with parameters (needs
   parameter names of lambdas at compile time).
3. **Not extracted yet**: `template` (html.template depends on it, literal
   checks in sema), `migrate` (the `zell data` CLI is still in the
   compiler).
4. #21 init order; Windows: #20, #2, #1, #7/#8, #13; #19 gcc -Werror.

## 2026-11-28

### Done

- **Windows issues**: #5 (println lines under one stdout lock,
  `zell_print_begin/end`, ABI.md 9), #6 (8 MiB stack for Windows exes),
  #10 (ftruncate of O_APPEND descriptors via ReOpenFile), #4 (SQLite always
  bound at run time on Windows), #11 (PR #18, test-wine on native Windows),
  #12 decided and done: source paths print with `/` everywhere (traces,
  backtraces, `Frame.File`, diagnostics; `span::shown_path`,
  `zell__path_under`), #17 (stale docs). Opened #19 (gcc 15/16 `-Werror`),
  #20 (Windows timers on the 15.6 ms tick).
- **LLVM 23 only** (9d2047f): bin/lld from static LLVM 23 + lld
  (`LLD_PREFIX` for Homebrew's separate lld), compiler-rt 23.1.6 builtins
  from the llvm-project tarball, setup.sh/CI without LLVM 18. Verified in
  WSL (static LLD 23.1.6, all Linux/Windows bundle triples, hello linked and
  run for linux-amd64-musl and windows-amd64). Not yet run:
  `inputs.yml` (the prebuilt keys changed: run it before the next release),
  the macOS jobs.
- **web moved to zell-lang/web** (bf5d8ea there): sources from the tag
  `web-in-tree`; what sema/web.rs generated is now Zell on static
  reflection (`src/web_gen.zl` DI, `src/web_ctl.zl` controllers, dispatch,
  minimal API). Capitalised attributes (`@Route`, `@Get`, `@Body`,
  `@Validate`, ...; `web.Validate<T>` -> `ValidateValue<T>`), minimal API
  without parameters (user decisions). example-web-service uses it
  (b3f5bcc there): `zell test` 7/7, the server serves its CRUD.
- **Language changes for web** (all with spec tests and DESIGN.md):
  - 5de1d87 errors.As with a `*E` type-parameter target checked per
    instantiation;
  - 2f4944a `net.http.test.Serve` reads SendFile bodies;
  - 0e70e7b `for m in reflect.TypeOf<T>().Methods` unrolled per
    instantiation (constructor injection by `New`'s parameters);
  - 740e55d generic methods overloaded by the number of type parameters
    (`AddSingleton<T>` and `AddSingleton<I, T>`).
- Bench server 176.53.227.140 is gone; Linux work runs in WSL, Windows
  work natively (see CLAUDE.md "Web service performance").

### Next

1. **web leftovers**: port `tests/spec/web` (web-in-tree) as package
   tests (4 of 23 pass as is: rewrite for capitalised attributes, minimal
   API handlers into controllers, compile-error tests that became Build
   errors); `MapControllers<A, B, ...>` via arity overloads; FRAMEWORK.md /
   EXTRACTION.md / CLAUDE.md roadmap item 2.
2. **Release 0.2.2** so the CI of web and example-web-service (they install
   the latest release) goes green: `gh workflow run inputs.yml` first, then
   `release.yml -f tag=v0.2.2 -f dry_run=false`.
3. **Extract the other packages** (docs/EXTRACTION.md): postgres, s3,
   kafka, redis, blob, template, then db/sqlite/migrate.
4. Windows: #20 timers, #2 first write after dial, #1 roots, #7/#8, #13.
