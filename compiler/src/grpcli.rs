//! `zell grpc ...`: Zell source from .proto files (grpcpla.md step 5).
//!
//! * `zell grpc <file.proto>... [-o dir] [-I dir]... [--namespace ns]`
//!   reads proto3 messages, enums and services — imports are resolved
//!   against the importing file's directory and the `-I` paths — and
//!   writes one `.zl` per input file next to it (or into `-o`): structs
//!   with `@protobuf.Proto` tags, enums, a client struct per service and a
//!   `Register` function. These are the stubs of github.com/zell-lang/grpc
//!   and github.com/zell-lang/protobuf.
//!
//! The generator is a native port of `grpc-gen` (the Zell tool of the grpc
//! repository): the compiler cannot run a package tool, so the two keep the
//! same emitted shape and mirror each other's golden tests. A type from an
//! imported package is written as `otherpkg.Type` and the file gets an
//! `import otherpkg` line.
//!
//! Not supported yet: oneof, nested declarations, non-sequential enum
//! values, extensions and proto2.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

const USAGE: &str = "\
usage: zell grpc <file.proto>... [options]

Writes Zell source for the proto3 messages, enums and services of the
files: structs with @protobuf.Proto tags, a client per service and a
Register function (github.com/zell-lang/grpc).

options:
  -o, --out <dir>          output directory (default: next to each .proto)
  -I, --proto-path <dir>   a directory to search for imports (repeatable)
  --namespace <ns>         namespace of the generated files (default: the proto package)
  -h, --help               this help";

// ---- the parsed shape ---------------------------------------------------------

struct Field {
    name: String,
    // as written: "string", "common.Id", "map<string,int32>"
    typ: String,
    num: i32,
    repeated: bool,
}

struct Message {
    name: String,
    fields: Vec<Field>,
}

struct EnumDecl {
    name: String,
    values: Vec<String>,
    nums: Vec<i32>,
}

struct Rpc {
    name: String,
    input: String,
    output: String,
    client_stream: bool,
    server_stream: bool,
}

struct Service {
    name: String,
    rpcs: Vec<Rpc>,
}

struct ProtoFile {
    path: PathBuf,
    pkg: String,
    imports: Vec<String>,
    messages: Vec<Message>,
    enums: Vec<EnumDecl>,
    services: Vec<Service>,
}

// ---- the scanner ------------------------------------------------------------------

struct Scanner<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    file: String,
}

fn starts_ident(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

impl<'a> Scanner<'a> {
    fn new(src: &'a str, file: &Path) -> Self {
        Scanner {
            src: src.as_bytes(),
            pos: 0,
            line: 1,
            file: file.display().to_string(),
        }
    }

    fn err<T>(&self, msg: impl Into<String>) -> Result<T, String> {
        Err(format!("{}:{}: proto: {}", self.file, self.line, msg.into()))
    }

    fn skip_space(&mut self) {
        loop {
            if self.pos >= self.src.len() {
                return;
            }
            let c = self.src[self.pos];
            if c == b' ' || c == b'\t' || c == b'\r' {
                self.pos += 1;
                continue;
            }
            if c == b'\n' {
                self.line += 1;
                self.pos += 1;
                continue;
            }
            if c == b'/' && self.pos + 1 < self.src.len() {
                let n = self.src[self.pos + 1];
                if n == b'/' {
                    while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                        self.pos += 1;
                    }
                    continue;
                }
                if n == b'*' {
                    self.pos += 2;
                    while self.pos + 1 < self.src.len() {
                        if self.src[self.pos] == b'\n' {
                            self.line += 1;
                        }
                        if self.src[self.pos] == b'*' && self.src[self.pos + 1] == b'/' {
                            self.pos += 2;
                            break;
                        }
                        self.pos += 1;
                    }
                    continue;
                }
            }
            return;
        }
    }

    /// One token: an identifier (dots inside allowed, so `test.Echo` is one
    /// word), a number (a leading `-` allowed) or one punctuation character.
    fn word(&mut self) -> Result<String, String> {
        self.skip_space();
        if self.pos >= self.src.len() {
            return Ok(String::new());
        }
        let start = self.pos;
        let c = self.src[self.pos];
        if starts_ident(c) {
            self.pos += 1;
            while self.pos < self.src.len() {
                let d = self.src[self.pos];
                if d.is_ascii_alphanumeric() || d == b'_' {
                    self.pos += 1;
                    continue;
                }
                if d == b'.'
                    && self.pos + 1 < self.src.len()
                    && starts_ident(self.src[self.pos + 1])
                {
                    self.pos += 1;
                    continue;
                }
                break;
            }
            return Ok(String::from_utf8_lossy(&self.src[start..self.pos]).into_owned());
        }
        if c.is_ascii_digit() || c == b'-' {
            self.pos += 1;
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            return Ok(String::from_utf8_lossy(&self.src[start..self.pos]).into_owned());
        }
        self.pos += 1;
        Ok(String::from_utf8_lossy(&self.src[start..self.pos]).into_owned())
    }

    fn peek(&mut self) -> Result<String, String> {
        let save = self.pos;
        let line = self.line;
        let w = self.word()?;
        self.pos = save;
        self.line = line;
        Ok(w)
    }

    fn expect(&mut self, want: &str) -> Result<(), String> {
        let got = self.word()?;
        if got != want {
            return self.err(format!("expected `{want}`, found `{got}`"));
        }
        Ok(())
    }

    fn number(&mut self) -> Result<i32, String> {
        let w = self.word()?;
        w.parse::<i32>()
            .map_err(|_| format!("{}:{}: proto: `{}` is not a number", self.file, self.line, w))
    }
}

// ---- parsing -----------------------------------------------------------------------

fn skip_stmt(s: &mut Scanner) -> Result<(), String> {
    let mut depth = 0i32;
    loop {
        let w = s.word()?;
        if w.is_empty() {
            return Ok(());
        }
        if w == ";" && depth == 0 {
            return Ok(());
        }
        if w == "{" {
            depth += 1;
            continue;
        }
        if w == "}" {
            depth -= 1;
            if depth <= 0 {
                return Ok(());
            }
        }
    }
}

fn skip_bracket(s: &mut Scanner) -> Result<(), String> {
    let mut depth = 0i32;
    loop {
        let w = s.word()?;
        if w.is_empty() {
            return Ok(());
        }
        if w == "]" && depth == 0 {
            return Ok(());
        }
        if w == "[" {
            depth += 1;
        }
        if w == "]" {
            depth -= 1;
        }
    }
}

fn parse_message(s: &mut Scanner) -> Result<Message, String> {
    let name = s.word()?;
    s.expect("{")?;
    let mut m = Message {
        name,
        fields: Vec::new(),
    };
    loop {
        let w = s.word()?;
        if w.is_empty() {
            return s.err(format!("message {} is not closed", m.name));
        }
        if w == "}" {
            return Ok(m);
        }
        if w == "option" || w == "reserved" {
            skip_stmt(s)?;
            continue;
        }
        if w == "message" || w == "enum" {
            return s.err(format!(
                "nested declarations are not supported yet (in {})",
                m.name
            ));
        }
        if w == "oneof" {
            return s.err(format!("oneof is not supported yet (in {})", m.name));
        }
        let mut repeated = false;
        let mut typ = w;
        if typ == "repeated" {
            repeated = true;
            typ = s.word()?;
        }
        if s.peek()? == "<" {
            s.expect("<")?;
            let k = s.word()?;
            s.expect(",")?;
            let v = s.word()?;
            s.expect(">")?;
            typ = format!("map<{k},{v}>");
        }
        let name = s.word()?;
        s.expect("=")?;
        let num = s.number()?;
        if s.peek()? == "[" {
            s.expect("[")?;
            skip_bracket(s)?;
        }
        s.expect(";")?;
        m.fields.push(Field {
            name,
            typ,
            num,
            repeated,
        });
    }
}

fn parse_enum(s: &mut Scanner) -> Result<EnumDecl, String> {
    let name = s.word()?;
    s.expect("{")?;
    let mut e = EnumDecl {
        name,
        values: Vec::new(),
        nums: Vec::new(),
    };
    loop {
        let w = s.word()?;
        if w.is_empty() {
            return s.err(format!("enum {} is not closed", e.name));
        }
        if w == "}" {
            return Ok(e);
        }
        if w == "option" || w == "reserved" {
            skip_stmt(s)?;
            continue;
        }
        s.expect("=")?;
        let n = s.number()?;
        if s.peek()? == "[" {
            s.expect("[")?;
            skip_bracket(s)?;
        }
        s.expect(";")?;
        e.values.push(w);
        e.nums.push(n);
    }
}

fn parse_rpc(s: &mut Scanner) -> Result<Rpc, String> {
    let name = s.word()?;
    s.expect("(")?;
    let mut r = Rpc {
        name,
        input: String::new(),
        output: String::new(),
        client_stream: false,
        server_stream: false,
    };
    if s.peek()? == "stream" {
        s.word()?;
        r.client_stream = true;
    }
    r.input = s.word()?;
    s.expect(")")?;
    s.expect("returns")?;
    s.expect("(")?;
    if s.peek()? == "stream" {
        s.word()?;
        r.server_stream = true;
    }
    r.output = s.word()?;
    s.expect(")")?;
    if s.peek()? == "{" {
        skip_stmt(s)?;
    } else {
        s.expect(";")?;
    }
    Ok(r)
}

fn parse_service(s: &mut Scanner) -> Result<Service, String> {
    let name = s.word()?;
    s.expect("{")?;
    let mut sv = Service {
        name,
        rpcs: Vec::new(),
    };
    loop {
        let w = s.word()?;
        if w.is_empty() {
            return s.err(format!("service {} is not closed", sv.name));
        }
        if w == "}" {
            return Ok(sv);
        }
        if w == "option" {
            skip_stmt(s)?;
            continue;
        }
        if w == "rpc" {
            sv.rpcs.push(parse_rpc(s)?);
            continue;
        }
        return s.err(format!("unexpected `{w}` in service {}", sv.name));
    }
}

fn parse(src: &str, path: &Path) -> Result<ProtoFile, String> {
    let mut f = ProtoFile {
        path: path.to_path_buf(),
        pkg: String::new(),
        imports: Vec::new(),
        messages: Vec::new(),
        enums: Vec::new(),
        services: Vec::new(),
    };
    let mut s = Scanner::new(src, path);
    loop {
        let w = s.word()?;
        if w.is_empty() {
            return Ok(f);
        }
        if w == "syntax" || w == "option" {
            skip_stmt(&mut s)?;
            continue;
        }
        if w == "import" {
            // import ["public"|"weak"] "path";
            let mut t = s.word()?;
            if t == "public" || t == "weak" {
                t = s.word()?;
            }
            if t != "\"" {
                return s.err("an import path must be a quoted string");
            }
            let start = s.pos;
            while s.pos < s.src.len() && s.src[s.pos] != b'"' {
                s.pos += 1;
            }
            if s.pos >= s.src.len() {
                return s.err("unterminated import path");
            }
            let path = String::from_utf8_lossy(&s.src[start..s.pos]).into_owned();
            s.pos += 1;
            s.expect(";")?;
            f.imports.push(path);
            continue;
        }
        if w == "package" {
            f.pkg = s.word()?;
            s.expect(";")?;
            continue;
        }
        if w == "message" {
            f.messages.push(parse_message(&mut s)?);
            continue;
        }
        if w == "enum" {
            f.enums.push(parse_enum(&mut s)?);
            continue;
        }
        if w == "service" {
            f.services.push(parse_service(&mut s)?);
            continue;
        }
        return s.err(format!("unexpected `{w}`"));
    }
}

// ---- loading with imports ---------------------------------------------------------

/// Loads `path` and, recursively, its imports; returns the index of the
/// file in `out`. A file already loaded is not parsed again.
fn load(
    path: &Path,
    proto_paths: &[PathBuf],
    seen: &mut HashMap<PathBuf, usize>,
    out: &mut Vec<ProtoFile>,
) -> Result<usize, String> {
    let canon = std::fs::canonicalize(path)
        .map_err(|e| format!("zell grpc: {}: {e}", path.display()))?;
    if let Some(&i) = seen.get(&canon) {
        return Ok(i);
    }
    let src = std::fs::read_to_string(&canon)
        .map_err(|e| format!("zell grpc: {}: {e}", canon.display()))?;
    let mut f = parse_source(&src, &canon)?;
    let dir = canon.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    for imp in std::mem::take(&mut f.imports) {
        let mut found: Option<PathBuf> = None;
        let mut candidates: Vec<PathBuf> = vec![dir.join(&imp)];
        for p in proto_paths {
            candidates.push(p.join(&imp));
        }
        for c in candidates {
            if c.is_file() {
                found = Some(c);
                break;
            }
        }
        let Some(imp_path) = found else {
            return Err(format!(
                "zell grpc: {}: cannot find the import \"{}\" (searched its directory and the -I paths)",
                canon.display(),
                imp
            ));
        };
        load(&imp_path, proto_paths, seen, out)?;
    }
    let idx = out.len();
    out.push(f);
    seen.insert(canon, idx);
    Ok(idx)
}

/// Like `parse`, but stops at the first error with the file:line prefix.
fn parse_source(src: &str, path: &Path) -> Result<ProtoFile, String> {
    parse(src, path)
}

// ---- the type index -----------------------------------------------------------------

struct TypeIndex {
    // message or enum name -> the packages declaring it
    by_name: HashMap<String, Vec<String>>,
    pkgs: Vec<String>,
}

impl TypeIndex {
    fn build(files: &[ProtoFile]) -> TypeIndex {
        let mut idx = TypeIndex {
            by_name: HashMap::new(),
            pkgs: Vec::new(),
        };
        for f in files {
            if !f.pkg.is_empty() && !idx.pkgs.contains(&f.pkg) {
                idx.pkgs.push(f.pkg.clone());
            }
            for m in &f.messages {
                idx.add(&m.name, &f.pkg);
            }
            for e in &f.enums {
                idx.add(&e.name, &f.pkg);
            }
        }
        idx
    }

    fn add(&mut self, name: &str, pkg: &str) {
        let v = self.by_name.entry(name.to_string()).or_default();
        if !v.iter().any(|p| p == pkg) {
            v.push(pkg.to_string());
        }
    }

    /// Resolves a message or enum reference to the Zell type: the plain
    /// name in the same package, `pkg.Name` otherwise; `foreign` says which
    /// package to import.
    fn resolve(
        &self,
        raw: &str,
        pkg: &str,
        file: &Path,
    ) -> Result<(String, Option<String>), String> {
        let t = raw.trim();
        let t = t.strip_prefix('.').unwrap_or(t);
        if let Some(dot) = t.rfind('.') {
            let (p, n) = (&t[..dot], &t[dot + 1..]);
            if self.pkgs.iter().any(|x| x == p) && self.by_name.get(n).is_some_and(|v| v.iter().any(|x| x == p)) {
                if p == pkg {
                    return Ok((n.to_string(), None));
                }
                return Ok((format!("{p}.{n}"), Some(p.to_string())));
            }
        }
        match self.by_name.get(t) {
            None => Err(format!(
                "zell grpc: {}: unknown message or enum type `{}`",
                file.display(),
                raw
            )),
            Some(pkgs) => {
                if pkgs.iter().any(|p| p == pkg) {
                    return Ok((t.to_string(), None));
                }
                if pkgs.len() == 1 {
                    return Ok((format!("{}.{}", pkgs[0], t), Some(pkgs[0].clone())));
                }
                Err(format!(
                    "zell grpc: {}: the type `{}` is declared in several packages ({}); qualify it",
                    file.display(),
                    raw,
                    pkgs.join(", ")
                ))
            }
        }
    }
}

/// Maps a proto map key type to the Zell one.
fn key_type(t: &str) -> Result<&'static str, String> {
    Ok(match t {
        "int32" => "int32",
        "int64" | "sint64" | "sfixed64" => "int",
        "uint32" | "fixed32" => "uint32",
        "uint64" | "fixed64" => "uint",
        "sint32" | "sfixed32" => "int",
        "bool" => "bool",
        "string" => "string",
        _ => {
            return Err(format!(
                "zell grpc: a map key cannot be `{t}` (use an integer, bool or string)"
            ))
        }
    })
}

/// The Zell type of a proto type and the @Proto override ("" when none).
fn type_of(
    raw: &str,
    pkg: &str,
    file: &Path,
    index: &TypeIndex,
    foreign: &mut Vec<String>,
) -> Result<(String, String), String> {
    let t = raw.trim();
    if let Some(inner) = t.strip_prefix("map<").and_then(|r| r.strip_suffix('>')) {
        let Some((k, v)) = inner.split_once(',') else {
            return Err(format!("zell grpc: {}: bad map type `{t}`", file.display()));
        };
        let kz = key_type(k.trim())?;
        let (vz, ov) = type_of(v.trim(), pkg, file, index, foreign)?;
        if !ov.is_empty() {
            return Err(format!(
                "zell grpc: {}: a map value cannot carry the wire type `{ov}`",
                file.display()
            ));
        }
        return Ok((format!("map[{kz}]{vz}"), String::new()));
    }
    let scalar = match t {
        "double" => Some(("float", "")),
        "float" => Some(("float32", "")),
        "int32" => Some(("int32", "")),
        "int64" => Some(("int", "")),
        "uint32" => Some(("uint32", "")),
        "uint64" => Some(("uint", "")),
        "sint32" => Some(("int", "sint32")),
        "sint64" => Some(("int", "sint64")),
        "fixed32" => Some(("uint32", "fixed32")),
        "fixed64" => Some(("uint", "fixed64")),
        "sfixed32" => Some(("int", "sfixed32")),
        "sfixed64" => Some(("int", "sfixed64")),
        "bool" => Some(("bool", "")),
        "string" => Some(("string", "")),
        "bytes" => Some(("[]byte", "bytes")),
        _ => None,
    };
    if let Some((z, o)) = scalar {
        return Ok((z.to_string(), o.to_string()));
    }
    let (name, pkg_opt) = index.resolve(t, pkg, file)?;
    if let Some(p) = pkg_opt {
        if !foreign.iter().any(|x| *x == p) {
            foreign.push(p);
        }
    }
    Ok((name, String::new()))
}

// ---- the emitter ---------------------------------------------------------------------

/// camel makes a Zell field name from a proto one: customer_id -> CustomerId.
fn camel(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut up = true;
    for c in s.chars() {
        if c == '_' {
            up = true;
            continue;
        }
        if up {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        up = false;
    }
    out
}

fn lower_first(s: &str) -> String {
    let mut it = s.chars();
    match it.next() {
        Some(c) => c.to_lowercase().collect::<String>() + it.as_str(),
        None => String::new(),
    }
}

fn handler_type(r: &Rpc, input: &str, output: &str) -> String {
    if r.client_stream && r.server_stream {
        return format!("func(*grpc.Call, *grpc.RecvStream<{input}>, *grpc.Stream<{output}>) Task<void!>");
    }
    if r.client_stream {
        return format!("func(*grpc.Call, *grpc.RecvStream<{input}>) Task<{output}!>");
    }
    if r.server_stream {
        return format!("func(*grpc.Call, {input}, *grpc.Stream<{output}>) Task<void!>");
    }
    format!("func(*grpc.Call, {input}) Task<{output}!>")
}

fn emit(
    f: &ProtoFile,
    ns: &str,
    index: &TypeIndex,
) -> Result<String, String> {
    let mut foreign: Vec<String> = Vec::new();
    let mut body = String::new();
    for e in &f.enums {
        for (i, n) in e.nums.iter().enumerate() {
            if *n != i as i32 {
                return Err(format!(
                    "zell grpc: enum {}: only the values 0, 1, 2, ... are supported yet (found {} at {})",
                    e.name, n, e.values[i]
                ));
            }
        }
        body.push_str(&format!("enum {} {{\n", e.name));
        for v in &e.values {
            body.push_str(&format!("    {v}\n"));
        }
        body.push_str("}\n\n");
    }
    for m in &f.messages {
        body.push_str(&format!("struct {} {{\n", m.name));
        for fld in &m.fields {
            let (zt, ov) = type_of(&fld.typ, &f.pkg, &f.path, index, &mut foreign)?;
            let mut line = format!("    @protobuf.Proto({}", fld.num);
            if !ov.is_empty() {
                line.push_str(&format!(", type: \"{ov}\""));
            }
            line.push_str(&format!(") {} ", camel(&fld.name)));
            if fld.repeated {
                if fld.typ.starts_with("map<") {
                    return Err(format!(
                        "zell grpc: {}.{}: a map cannot be repeated",
                        m.name, fld.name
                    ));
                }
                line.push('[');
                line.push(']');
            }
            line.push_str(&zt);
            line.push('\n');
            body.push_str(&line);
        }
        body.push_str("}\n\n");
    }
    for sv in &f.services {
        let full = if f.pkg.is_empty() {
            sv.name.clone()
        } else {
            format!("{}.{}", f.pkg, sv.name)
        };
        // resolve the rpc types into their Zell names first
        let mut types: Vec<(String, String)> = Vec::new();
        for r in &sv.rpcs {
            let (i, _) = type_of(&r.input, &f.pkg, &f.path, index, &mut foreign)?;
            let (o, _) = type_of(&r.output, &f.pkg, &f.path, index, &mut foreign)?;
            types.push((i, o));
        }
        body.push_str(&format!(
            "// {}Client is the client of the {} service.\n",
            sv.name, full
        ));
        body.push_str(&format!("struct {}Client {{\n    c *grpc.Client\n", sv.name));
        for (k, r) in sv.rpcs.iter().enumerate() {
            let (input, output) = (&types[k].0, &types[k].1);
            body.push('\n');
            if r.client_stream && r.server_stream {
                body.push_str(&format!(
                    "    func {}(o grpc.CallOptions) Task<*grpc.ClientBidi<{input}, {output}>!> {{\n",
                    r.name
                ));
                body.push_str(&format!(
                    "        return this.c.OpenBidi<{input}, {output}>(\"{full}\", \"{}\", o)\n",
                    r.name
                ));
            } else if r.client_stream {
                body.push_str(&format!(
                    "    func {}(o grpc.CallOptions) *grpc.SendStream<{input}, {output}> {{\n",
                    r.name
                ));
                body.push_str(&format!(
                    "        return this.c.OpenSend<{input}, {output}>(\"{full}\", \"{}\", o)\n",
                    r.name
                ));
            } else if r.server_stream {
                body.push_str(&format!(
                    "    func {}(req {input}, o grpc.CallOptions) Task<*grpc.ClientStream<{output}>!> {{\n",
                    r.name
                ));
                body.push_str(&format!(
                    "        return this.c.OpenStream<{input}, {output}>(\"{full}\", \"{}\", req, o)\n",
                    r.name
                ));
            } else {
                body.push_str(&format!(
                    "    func {}(req {input}, o grpc.CallOptions) Task<{output}!> {{\n",
                    r.name
                ));
                body.push_str(&format!(
                    "        return this.c.Call<{input}, {output}>(\"{full}\", \"{}\", req, o)\n",
                    r.name
                ));
            }
            body.push_str("    }\n");
        }
        body.push_str("}\n\n");
        body.push_str(&format!(
            "func New{}Client(c *grpc.Client) *{}Client {{\n    return new {}Client{{c: c}}\n}}\n\n",
            sv.name, sv.name, sv.name
        ));
        body.push_str(&format!("// Register{} registers the {full} service.\n", sv.name));
        if sv.rpcs.is_empty() {
            body.push_str(&format!("func Register{}(s *grpc.Server) {{\n}}\n\n", sv.name));
            continue;
        }
        body.push_str(&format!("func Register{}(\n    s *grpc.Server,\n", sv.name));
        for (k, r) in sv.rpcs.iter().enumerate() {
            let (input, output) = (&types[k].0, &types[k].1);
            body.push_str(&format!(
                "    {}Fn {},\n",
                lower_first(&r.name),
                handler_type(r, input, output)
            ));
        }
        body.push_str(") {\n");
        for (k, r) in sv.rpcs.iter().enumerate() {
            let (input, output) = (&types[k].0, &types[k].1);
            let fn_name = format!("{}Fn", lower_first(&r.name));
            if r.client_stream && r.server_stream {
                body.push_str(&format!(
                    "    s.Bidi<{input}, {output}>(\"{full}\", \"{}\", {fn_name})\n",
                    r.name
                ));
            } else if r.client_stream {
                body.push_str(&format!(
                    "    s.StreamIn<{input}, {output}>(\"{full}\", \"{}\", {fn_name})\n",
                    r.name
                ));
            } else if r.server_stream {
                body.push_str(&format!(
                    "    s.Stream<{input}, {output}>(\"{full}\", \"{}\", {fn_name})\n",
                    r.name
                ));
            } else {
                body.push_str(&format!(
                    "    s.Handle<{input}, {output}>(\"{full}\", \"{}\", {fn_name})\n",
                    r.name
                ));
            }
        }
        body.push_str("}\n\n");
    }
    let source = f
        .path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = String::new();
    out.push_str(&format!(
        "// Generated by zell grpc from {source}. Do not edit.\n\nnamespace {ns}\n"
    ));
    if !f.messages.is_empty() {
        out.push_str("\nimport protobuf\n");
    }
    if !f.services.is_empty() {
        out.push_str("\nimport grpc\n");
    }
    for p in &foreign {
        out.push_str(&format!("\nimport {p}\n"));
    }
    out.push('\n');
    out.push_str(&body);
    Ok(out)
}

// ---- the command -----------------------------------------------------------------------

fn valid_ns(ns: &str) -> bool {
    !ns.is_empty()
        && ns.split('.').all(|part| {
            !part.is_empty()
                && !part.as_bytes()[0].is_ascii_digit()
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

pub fn run(args: &[String]) -> Result<i32, String> {
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut out_dir: Option<PathBuf> = None;
    let mut proto_paths: Vec<PathBuf> = Vec::new();
    let mut namespace: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(0);
            }
            "-o" | "--out" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("zell grpc: {} needs a directory", args[i - 1]))?;
                out_dir = Some(PathBuf::from(v));
            }
            "-I" | "--proto-path" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| format!("zell grpc: {} needs a directory", args[i - 1]))?;
                proto_paths.push(PathBuf::from(v));
            }
            "--namespace" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| "zell grpc: --namespace needs a value".to_string())?;
                namespace = Some(v.clone());
            }
            a if a.starts_with('-') => {
                return Err(format!("zell grpc: unknown option `{a}`\n{USAGE}"));
            }
            a => inputs.push(PathBuf::from(a)),
        }
        i += 1;
    }
    if inputs.is_empty() {
        println!("{USAGE}");
        return Ok(2);
    }
    if let Some(ns) = &namespace {
        if !valid_ns(ns) {
            return Err(format!(
                "zell grpc: `{ns}` is not a valid Zell namespace"
            ));
        }
    }
    let mut files: Vec<ProtoFile> = Vec::new();
    let mut seen = HashMap::new();
    let mut gen: Vec<usize> = Vec::new();
    for p in &inputs {
        gen.push(load(p, &proto_paths, &mut seen, &mut files)?);
    }
    let index = TypeIndex::build(&files);
    if namespace.is_some() {
        let mut pkgs: Vec<&str> = Vec::new();
        for idx in &gen {
            let p = files[*idx].pkg.as_str();
            if !pkgs.contains(&p) {
                pkgs.push(p);
            }
        }
        if pkgs.len() > 1 {
            return Err(
                "zell grpc: --namespace needs a single proto package among the generated files"
                    .to_string(),
            );
        }
    }
    for idx in gen {
        let f = &files[idx];
        let ns = match &namespace {
            Some(n) => n.clone(),
            None => {
                if !valid_ns(&f.pkg) {
                    return Err(format!(
                        "zell grpc: {}: the .proto has no usable package; pass --namespace",
                        f.path.display()
                    ));
                }
                f.pkg.clone()
            }
        };
        let code = emit(f, &ns, &index)?;
        let stem = f
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "out".to_string());
        let dir = match &out_dir {
            Some(d) => d.clone(),
            None => f
                .path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(".")),
        };
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("zell grpc: {}: {e}", dir.display()))?;
        let outp = dir.join(format!("{stem}.zl"));
        std::fs::write(&outp, code)
            .map_err(|e| format!("zell grpc: {}: {e}", outp.display()))?;
        println!("wrote {}", outp.display());
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"syntax = "proto3";

package test;

// A request.
message EchoRequest {
    string text = 1;
    repeated int64 ids = 2;
    map<string, int32> tags = 3;
    bytes blob = 4;
}

enum Color {
    RED = 0;
    GREEN = 1;
}

service Echo {
    rpc Say(EchoRequest) returns (EchoRequest);
    rpc Chat(stream EchoRequest) returns (stream EchoRequest);
}
"#;

    fn load_text(name: &str, text: &str) -> Result<(Vec<ProtoFile>, TypeIndex), String> {
        let dir = std::env::temp_dir().join(format!(
            "zell-grpc-test-{}-{}",
            std::process::id(),
            name
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.proto"));
        std::fs::write(&path, text).unwrap();
        let mut files = Vec::new();
        let mut seen = HashMap::new();
        load(&path, &[], &mut seen, &mut files)?;
        let index = TypeIndex::build(&files);
        Ok((files, index))
    }

    #[test]
    fn golden_sample() {
        let (files, index) = load_text("sample", SAMPLE).unwrap();
        let code = emit(&files[0], "demo", &index).unwrap();
        let want = "// Generated by zell grpc from sample.proto. Do not edit.

namespace demo

import protobuf

import grpc

enum Color {
    RED
    GREEN
}

struct EchoRequest {
    @protobuf.Proto(1) Text string
    @protobuf.Proto(2) Ids []int
    @protobuf.Proto(3) Tags map[string]int32
    @protobuf.Proto(4, type: \"bytes\") Blob []byte
}

// EchoClient is the client of the test.Echo service.
struct EchoClient {
    c *grpc.Client

    func Say(req EchoRequest, o grpc.CallOptions) Task<EchoRequest!> {
        return this.c.Call<EchoRequest, EchoRequest>(\"test.Echo\", \"Say\", req, o)
    }

    func Chat(o grpc.CallOptions) Task<*grpc.ClientBidi<EchoRequest, EchoRequest>!> {
        return this.c.OpenBidi<EchoRequest, EchoRequest>(\"test.Echo\", \"Chat\", o)
    }
}

func NewEchoClient(c *grpc.Client) *EchoClient {
    return new EchoClient{c: c}
}

// RegisterEcho registers the test.Echo service.
func RegisterEcho(
    s *grpc.Server,
    sayFn func(*grpc.Call, EchoRequest) Task<EchoRequest!>,
    chatFn func(*grpc.Call, *grpc.RecvStream<EchoRequest>, *grpc.Stream<EchoRequest>) Task<void!>,
) {
    s.Handle<EchoRequest, EchoRequest>(\"test.Echo\", \"Say\", sayFn)
    s.Bidi<EchoRequest, EchoRequest>(\"test.Echo\", \"Chat\", chatFn)
}

";
        assert_eq!(code, want);
    }

    #[test]
    fn imports_resolve_across_packages() {
        let dir = std::env::temp_dir().join(format!(
            "zell-grpc-test-imports-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("common.proto"),
            "syntax = \"proto3\";\npackage common;\nmessage Id {\n    int64 value = 1;\n}\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("api.proto"),
            "syntax = \"proto3\";\npackage api;\nimport \"common.proto\";\nmessage Req {\n    common.Id id = 1;\n    uint32 page = 2;\n}\nservice Api {\n    rpc Get(Req) returns (common.Id);\n}\n",
        )
        .unwrap();
        let mut files = Vec::new();
        let mut seen = HashMap::new();
        load(&dir.join("api.proto"), &[], &mut seen, &mut files).unwrap();
        let index = TypeIndex::build(&files);
        let api = files.iter().position(|f| f.pkg == "api").unwrap();
        let code = emit(&files[api], "api", &index).unwrap();
        assert!(code.contains("\nimport common\n"), "{code}");
        assert!(code.contains("Id common.Id"), "{code}");
        assert!(code.contains("Task<common.Id!>"), "{code}");
    }

    #[test]
    fn import_not_found() {
        let dir = std::env::temp_dir().join(format!(
            "zell-grpc-test-missing-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("bad.proto"),
            "syntax = \"proto3\";\npackage bad;\nimport \"nope.proto\";\nmessage M {\n    string a = 1;\n}\n",
        )
        .unwrap();
        let mut files = Vec::new();
        let mut seen = HashMap::new();
        let err = load(&dir.join("bad.proto"), &[], &mut seen, &mut files).unwrap_err();
        assert!(err.contains("cannot find the import \"nope.proto\""), "{err}");
    }

    #[test]
    fn diagnostics() {
        let cases = [
            ("oneof", "message M {\n    oneof x {\n        string a = 1;\n    }\n}\n", "oneof is not supported yet"),
            ("nested", "message M {\n    message N {\n        string a = 1;\n    }\n}\n", "nested declarations are not supported yet"),
            ("enum", "enum Bad {\n    A = 1;\n}\n", "only the values 0, 1, 2, ... are supported yet"),
            ("mapkey", "message M {\n    map<Msg, string> m = 1;\n    string x = 2;\n}\n", "a map key cannot be"),
            ("unknown", "message M {\n    Missing x = 1;\n}\n", "unknown message or enum type `Missing`"),
        ];
        for (name, src, want) in cases {
            // some are reported by the parser, some by the emitter
            let res = load_text(&format!("case-{name}"), src)
                .and_then(|(files, index)| emit(&files[0], "demo", &index));
            let err = res.unwrap_err();
            assert!(err.contains(want), "{name}: {err}");
        }
    }
}
