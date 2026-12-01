//! Rename of methods across the interface family: an interface method is
//! renamed together with every declaration that must keep its name (the
//! implementations of the interface and of the interfaces it satisfies,
//! the structs implementing those through one method), and the other way
//! round from an implementation.

use super::*;

const SRC: &str = r#"namespace app

import io

interface Store {
    func Put(key string) bool
}

interface CachedStore {
    func Put(key string) bool
    func Get(key string) bool
}

struct Mem {
    func Put(key string) bool {
        return true
    }

    func Get(key string) bool {
        return false
    }
}

enum Level {
    Low
    High

    func Put(key string) bool {
        return false
    }
}

func save(s Store) bool {
    return s.Put("a")
}

func open() Store {
    return Mem{}
}

func main() {
    var m = Mem{}
    var l = Level.High
    io.println(m.Put("x"), l.Put("y"), save(Mem{}), open().Put("z"))
}
"#;

fn rename(c: &mut Client, uri: &Url, pos: Position, to: &str) -> Result<WorkspaceEdit, String> {
    let id = c.send_request(request::Rename::METHOD, serde_json::to_value(RenameParams { text_document_position: tdp(uri, pos), new_name: to.into(), work_done_progress_params: Default::default() }).unwrap());
    let r = c.response(&id);
    match r.error {
        Some(e) => Err(e.message),
        None => Ok(serde_json::from_value(r.result.expect("rename result")).unwrap()),
    }
}

fn edits_in(edit: &WorkspaceEdit, uri: &Url) -> usize {
    edit.changes.as_ref().and_then(|c| c.get(uri)).map_or(0, |v| v.len())
}

/// Renames `to` at `needle` of `text`, applies the edits and returns the
/// new text; the project must still have no diagnostics.
fn renamed(c: &mut Client, uri: &Url, text: &str, needle: &str, delta: usize, to: &str) -> String {
    let edit = rename(c, uri, pos_of(text, needle, 0, delta), to).unwrap_or_else(|e| panic!("{needle} -> {to}: {e}"));
    let edits = edit.changes.as_ref().and_then(|c| c.get(uri)).cloned().unwrap_or_default();
    assert!(!edits.is_empty(), "{needle} -> {to}: no edits");
    let new = apply_edits(text, &edits);
    c.change(uri, 2, &new);
    assert_eq!(c.diagnostics(uri), vec![], "after renaming {needle} -> {to}:\n{new}");
    new
}

#[test]
fn renaming_an_interface_method_renames_the_family() {
    let (dir, uri) = project_with("main.zl", SRC);
    let mut c = Client::start(&dir);
    c.open(&uri, SRC);
    assert_eq!(c.diagnostics(&uri), vec![]);
    // From the interface: its own declaration, the interface satisfying
    // it, both implementations and every call.
    let edit = rename(&mut c, &uri, pos_of(SRC, "func Put(key string) bool\n}", 0, 5), "Write").unwrap();
    assert_eq!(edits_in(&edit, &uri), 8, "{edit:?}");
    let new = renamed(&mut c, &uri, SRC, "func Put(key string) bool\n}", 5, "Write");
    assert!(new.contains("interface Store {\n    func Write(key string) bool\n}"), "{new}");
    assert!(new.contains("interface CachedStore {\n    func Write(key string) bool\n    func Get"), "{new}");
    assert!(new.contains("    func Write(key string) bool {\n        return true"), "{new}");
    assert!(new.contains("    func Write(key string) bool {\n        return false"), "{new}");
    assert!(new.contains("return s.Write(\"a\")") && new.contains("m.Write(\"x\"), l.Write(\"y\")") && new.contains("open().Write(\"z\")"), "{new}");
    // The enum's `Put` is renamed too (once, in the enum).
    assert_eq!(new.matches("func Put").count(), 0, "{new}");
}

#[test]
fn renaming_an_implementation_renames_the_interface() {
    let (dir, uri) = project_with("main.zl", SRC);
    let mut c = Client::start(&dir);
    c.open(&uri, SRC);
    // From a struct method: the interfaces it satisfies, the interface
    // those satisfy, the enum implementing them and every call.
    let new = renamed(&mut c, &uri, SRC, "    func Put(key string) bool {\n        return true", 9, "Write");
    assert!(new.contains("interface Store {\n    func Write(key string) bool\n}"), "{new}");
    assert!(new.contains("interface CachedStore {\n    func Write(key string) bool\n    func Get"), "{new}");
    assert!(new.contains("return s.Write(\"a\")") && new.contains("open().Write(\"z\")"), "{new}");
}

#[test]
fn rename_refuses_a_family_member_in_the_standard_library() {
    let src = "namespace app\n\nimport io\n\nstruct File {\n    n int\n\n    func Close() void! {\n        return nil\n    }\n}\n\nfunc main() {\n    var f = File{n: 1}\n    try f.Close() catch err {\n        io.println(err.Message())\n    }\n}\n";
    let (dir, uri) = project_with("main.zl", src);
    let mut c = Client::start(&dir);
    c.open(&uri, src);
    let e = rename(&mut c, &uri, pos_of(src, "func Close", 0, 5), "Shut").expect_err("io.Closer");
    assert!(e.contains("io.Closer") && e.contains("standard library"), "{e}");
}


/// Renaming to a name a member of any declaration of the family already
/// has is refused: the interface or the implementation would lose a member
/// or gain a duplicate.
#[test]
fn rename_refuses_a_clash_in_any_implementation() {
    let (dir, uri) = project_with("main.zl", SRC);
    let mut c = Client::start(&dir);
    c.open(&uri, SRC);
    let e = rename(&mut c, &uri, pos_of(SRC, "func Put(key string) bool\n}", 0, 5), "Get").expect_err("CachedStore.Get");
    assert!(e.contains("clash") && e.contains("Get"), "{e}");
}

/// The interface in one file, the implementation and the calls in another.
#[test]
fn renaming_a_method_across_files() {
    const STORE: &str = "namespace app\n\ninterface Store {\n    func Put(key string) bool\n}\n\nstruct Mem {\n    func Put(key string) bool {\n        return true\n    }\n}\n";
    const MAIN: &str = "namespace app\n\nimport io\n\nfunc save(s Store) bool {\n    return s.Put(\"a\")\n}\n\nfunc main() {\n    var m = Mem{}\n    io.println(m.Put(\"x\"), save(Mem{}))\n}\n";
    let (dir, main_uri) = project_with("main.zl", MAIN);
    std::fs::write(dir.join("store.zl"), STORE).unwrap();
    let store_uri = Url::from_file_path(dir.join("store.zl")).unwrap();
    let mut c = Client::start(&dir);
    c.open(&main_uri, MAIN);
    c.open(&store_uri, STORE);
    assert_eq!(c.diagnostics(&main_uri), vec![]);
    let edit = rename(&mut c, &main_uri, pos_of(MAIN, "s.Put", 0, 2), "Write").unwrap();
    let changes = edit.changes.unwrap();
    assert_eq!(changes[&store_uri].len(), 2, "{changes:?}");
    assert_eq!(changes[&main_uri].len(), 2, "{changes:?}");
    let new_main = apply_edits(MAIN, &changes[&main_uri]);
    let new_store = apply_edits(STORE, &changes[&store_uri]);
    c.change(&main_uri, 2, &new_main);
    c.change(&store_uri, 2, &new_store);
    for (uri, text) in [(&main_uri, new_main), (&store_uri, new_store)] {
        assert_eq!(c.diagnostics(uri), vec![], "{uri}:\n{text}");
    }
}

/// A method promoted from an embedded struct: the interface it satisfies
/// through the promotion is renamed with the declaration.
#[test]
fn renaming_a_promoted_method() {
    const SRC: &str = "namespace app\n\ninterface Store {\n    func Put(key string) bool\n}\n\nstruct Base {\n    func Put(key string) bool {\n        return true\n    }\n}\n\nstruct Derived {\n    Base\n    n int\n}\n\nfunc save(s Store) bool {\n    return s.Put(\"a\")\n}\n\nfunc main() {\n    var d = Derived{n: 1}\n    io.println(d.Put(\"x\"), save(Derived{n: 2}))\n}\n";
    let (dir, uri) = project_with("main.zl", SRC);
    let mut c = Client::start(&dir);
    c.open(&uri, SRC);
    assert_eq!(c.diagnostics(&uri), vec![]);
    let new = renamed(&mut c, &uri, SRC, "func Put(key string) bool {\n        return true", 5, "Write");
    assert!(new.contains("interface Store {\n    func Write(key string) bool\n}"), "{new}");
    assert!(new.contains("return s.Write(\"a\")") && new.contains("d.Write(\"x\")"), "{new}");
}

/// A method the interface has a default body for: the declaration, its
/// body and the calls on values relying on it are renamed; nothing is
/// implemented twice.
#[test]
fn renaming_a_default_method() {
    const SRC: &str = "namespace app\n\ninterface Logger {\n    func Log(level int, msg string)\n    func Info(msg string) {\n        this.Log(1, msg)\n    }\n}\n\nstruct Console {\n    func Log(level int, msg string) {\n        io.println(level, msg)\n    }\n}\n\nfunc show(l Logger) {\n    l.Info(\"there\")\n}\n\nfunc main() {\n    show(Console{})\n}\n";
    let (dir, uri) = project_with("main.zl", SRC);
    let mut c = Client::start(&dir);
    c.open(&uri, SRC);
    assert_eq!(c.diagnostics(&uri), vec![]);
    let new = renamed(&mut c, &uri, SRC, "func Info(msg string)", 5, "Notice");
    assert!(new.contains("    func Notice(msg string) {\n        this.Log(1, msg)\n    }"), "{new}");
    assert!(new.contains("l.Notice(\"there\")"), "{new}");
    // The implementation keeps its own members.
    assert!(new.contains("    func Log(level int, msg string) {\n        io.println(level, msg)\n    }"), "{new}");
}

/// A type with a method of the name but another signature does not
/// satisfy the interface: it is neither renamed with it.
#[test]
fn another_signature_keeps_its_name() {
    const SRC: &str = "namespace app\n\ninterface Store {\n    func Put(key string) bool\n}\n\nstruct Mem {\n    func Put(key string) bool {\n        return true\n    }\n}\n\nstruct Counter {\n    func Put(key int) bool {\n        return false\n    }\n}\n\nfunc main() {\n    var m = Mem{}\n    var c = Counter{}\n    io.println(m.Put(\"x\"), c.Put(1))\n}\n";
    let (dir, uri) = project_with("main.zl", SRC);
    let mut c = Client::start(&dir);
    c.open(&uri, SRC);
    assert_eq!(c.diagnostics(&uri), vec![]);
    let new = renamed(&mut c, &uri, SRC, "func Put(key string) bool {\n        return true", 5, "Write");
    assert!(new.contains("func Write(key string) bool {\n        return true"), "{new}");
    assert!(new.contains("func Put(key int) bool {") && new.contains("c.Put(1)"), "{new}");
}

/// A method of a generic type is not in the symbol index (a known gap), so
/// renaming the interface method cannot update it: the rename is refused
/// rather than left half-done.
#[test]
fn renaming_an_interface_method_of_a_generic_implementation_is_refused() {
    const SRC: &str = "namespace app\n\nimport io\n\ninterface Getter {\n    func Get() int\n}\n\nstruct Box<T> {\n    V T\n\n    func Get() T {\n        return this.V\n    }\n}\n\nfunc main() {\n    var b = Box<int>{V: 1}\n    io.println(b.Get())\n    var g Getter = Box<int>{V: 2}\n    io.println(g.Get())\n}\n";
    let (dir, uri) = project_with("main.zl", SRC);
    let mut c = Client::start(&dir);
    c.open(&uri, SRC);
    assert_eq!(c.diagnostics(&uri), vec![]);
    let e = rename(&mut c, &uri, pos_of(SRC, "func Get() int", 0, 5), "Value").expect_err("app.Box.Get");
    assert!(e.contains("app.Box.Get") && e.contains("symbol index"), "{e}");
}
