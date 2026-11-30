# gRPC plan

How gRPC gets into Zell, in five steps. Step 0 is done: HTTP trailers in
`net.http` (commit `74cc2ef`) were the one blocker for even a unary call —
`grpc-status` and `grpc-message` travel in the trailers.

The acceptance rule for every step: a real gRPC peer sees the result. A
feature that only round-trips against itself does not count.

## Step 1 — deadlines and cancellation in `net.http` (server side done)

Needed by every RPC: a hanging call must be abortable, and `grpc-timeout`
must be enforced, not just parsed.

- `Request.Deadline` (absolute time from a parsed `Grpc-Timeout` or
  `Request.Timeout` on h1) and `Request.Done()` — a signal the handler can
  select on;
- the server cancels the handler's task at the deadline and answers
  `DEADLINE_EXCEEDED` (gRPC maps this to `grpc-status: 4`; plain HTTP gets
  `504`);
- a client `RST_STREAM(CANCEL)` reaches the handler as the same
  cancellation (h2 already detects the reset; it must wake the handler);
- the client can cancel an in-flight call (`RST_STREAM`, released
  connection), for `grpc-timeout` on the caller's side;
- tests: deadline firing mid-stream on h2 and on h1 chunked, client cancel
  releasing the response, no leaks under `--leak-check`.

Done: `Request.Deadline`/`HasDeadline`/`Done`/`Cancelled`; `Grpc-Timeout`
parsed on both protocols; the handler runs in a cancellable scope, the
deadline races it and the server answers `504` after a 1 s grace; an h2
`RST_STREAM` cancels the handler's scope (a streamed handler's write fails,
`tests/spec/stdlib/http_deadline.zl` covers h1, h2 and the reset).
Not done: the client cancelling its own in-flight call (the step-3 client
will cancel through `BodyReader.Close`, which already sends `RST_STREAM`).

## Step 2 — package `zell-lang/protobuf` (done, own repository)

A package, not a stdlib module (the user's decision): it updates on its own
schedule, like `orm` or `kafka`. Built on static reflection (`@Proto`
tags, `FieldInfo`), no run-time reflection:

- wire format: varint/zigzag, fixed32/64, length-delimited, packed
  repeated accepted, maps, enums (encode), unknown fields skipped;
- `Encode<T>`/`Decode<T>` on any struct with the tags;
- golden tests against the bytes of the protobuf spec — done:
  `src/tests/protobuf_test.zl` (docs' `08 96 01`/`12 07 ...`, sign
  extension, zigzag, fixed, nested, map, bytes, packed decode, unknown
  field, errors) and round trips.

Done: everything above, 4/4 tests. Not yet: decoding enums, `Timestamp`/
`Duration` mapped to `time.Time`/`time.Duration`, `oneof`, run-time `Any`.
The write-up is against `C:\Users\dvislobokov\src\protobuf`, commit
`631943d`; the GitHub repo and `v1.0.0` are to be created by hand.

## Step 3 — package `zell-lang/grpc`, unary slice (done, own repository)

- server: h2c and TLS, `content-type: application/grpc`, the 5-byte
  length-prefixed frames, `grpc-status`/`grpc-message` in trailers
  (percent-encoded message, only the status text, not the full error);
- typed registration `Handle<Q, R>(service, method, handler)` — no
  generated stubs, the handler is `func(*Call, Q) Task<R!>`; statuses via
  `grpc.NotFound(...)` & co, anything else UNKNOWN; clients receive a
  `*StatusError` (`CodeOf`, `errors.As`);
- client `NewClient(target)` + `Call<Q, R>` with `CallOptions{TimeoutMS,
  Metadata}`; `Grpc-Timeout` drives the `net.http` deadline, 504 maps to
  DEADLINE_EXCEEDED;
- `grpc.health.v1.Health/Check` on every server, `Server.SetHealth`;
- tests 5/5 (frames, percent-encoding, statuses, unary round trip,
  metadata, deadline, health), and **acceptance with grpcurl 3/3**
  (`scripts/interop.sh` + `interop/echo.proto`: Say, NOT_FOUND,
  UNIMPLEMENTED).

Not yet, as planned for the next waves: `@GrpcService` attribute discovery
(typed registration now), interceptors, `grpc-encoding: gzip`, a grpc-go
fixture calling our server and our client calling a grpc-go server (the
grpcurl check covers the wire today), streaming (step 4), reflection.

## Step 4 — streaming (all three shapes, both sides, done)

server-streaming, then client-streaming, then bidi:
- flow control and backpressure on the sender;
- cancellation propagates mid-stream in both directions;
- `CloseSend`/half-close semantics;
- `grpc.reflection.v1alpha.ServerReflection` (grpcurl introspection);
- response gzip;
- acceptance: streaming interop with `grpc-go` for all three shapes.

Done: **server streaming** — `Server.Stream<Q, R>` with `Stream.Send`
(write + `net.http` flush per message), `Client.OpenStream<Q, R>` with
`ClientStream.Recv` (`io.EOF` at the end, `*StatusError` otherwise, read
incrementally through `BodyReader`); a status returned after the first
message lands in the final trailers. **Client streaming** —
`Server.StreamIn<Q, R>` with `RecvStream.Recv` (incremental through
`Request.Reader` when the server runs with `StreamBodies`, from the
buffered body otherwise), `Client.OpenSend` + `Send` + `CloseAndRecv`
(the client buffers its messages: the `net.http` client sends a whole
body). **Bidi on the server** — `Server.Bidi<Q, R>` hands the handler a
`*RecvStream<Q>` and a `*Stream<R>`, so requests and replies interleave
(grpcurl's `Chat` echo proves it). Unary and server-streaming now read a
streamed body as well (with `StreamBodies` they used to see an empty
`Request.Body`). **Bidi on the client** — `Client.OpenBidi<Q, R>` with
`Send`, `Recv` and `CloseSend`: the request body streams through a
channel-backed pipe (`ClientRequest.BodyStream`) while `ReturnEarly` gives
the caller both directions before the server has answered; frame reading
is shared with server-streaming through `frameStream`. **gzip replies** —
`Server.UseGzip()` compresses messages of a kilobyte and up (frame flag 1,
`Grpc-Encoding: gzip`) when the caller accepts it, and the client
advertises gzip and decompresses unary and streamed replies.
**Reflection** — `grpc.reflection.v1alpha.ServerReflection` lists the
services and returns `FileDescriptorProto` bytes built from the compiled-in
`@Proto` metadata (json_name included), so grpcurl lists, describes and
calls without a .proto file. Tests 12/12, grpcurl interop 8/8
(client-streaming `Sum`, bidi `Chat`, reflection list and a call without a
.proto included).
Backpressure is explicit now: client streaming sends through a
channel-backed pipe of eight chunks (`Send` waits while it is full), and
server streaming and request reading are paced by the HTTP/2 flow-control
windows, which block the handler. The
acceptance of the step holds both ways: `scripts/interop.sh`
has grpcurl (grpc-go underneath) call our server, `scripts/interop-go.sh`
has our client call a grpc-go server (`interop/go`, a hand-coded codec — no
protoc here) — all four shapes in each direction.

## Step 5 — code generation (v1 done, the CLI subcommand left)

`zell grpc` from `.proto` files, in the shape of `zell data`:

Done: **`grpc-gen`** in the grpc repository, itself Zell: a proto3 reader
(package, messages with scalar/repeated/map/message fields, enums with
sequential values, services with unary and the three streaming shapes;
comments and `[options]` skipped) and an emitter — structs with
`@protobuf.Proto` tags, a client struct per service, a `Register`
function. `scripts/check-gen.sh` generates the stubs of
`interop/echo.proto` into `generator/check` and type-checks them against
the package (the output is proven to compile); golden tests cover the
output and the diagnostics.
Not done: the `zell grpc` subcommand in the compiler that wraps it
(`zell data`-style), import resolution, oneof, nested declarations,
non-sequential enum values, proto2.

## Out of scope for now

- HTTP/3, WebSocket-based gRPC (grpc-web);
- server reflection of generics;
- `Any` with dynamic type registry beyond the well-known set.
