//! Method families: a method declaration with every declaration that must
//! keep its name for the program's interface relations to hold — the
//! interface method and its implementations, the interfaces a type
//! implements through the same method, the implementations of those, and
//! the types that promote it from an embedded struct. Shared by rename
//! (`handlers.rs`) and change signature (`signature.rs`).
//!
//! The relation is the one of `Analysis::types` (structural interfaces:
//! a type satisfies an interface when its method set has every required
//! method with the interface's signature), so a family is read off the
//! type graph: from an interface, its subtypes (structs, enums and other
//! interfaces) with a method of the name; from a type, the interfaces it
//! satisfies with that method. Both directions repeat to a fixpoint.
//!
//! The standard library is not part of the symbol index (it is resolved
//! from [`zell::stdindex`]), so its declarations are named by the type
//! graph (`TypeShape::is_std`) and cannot be edited; the same holds for
//! the methods of generic types, which the index does not hold yet. A
//! family reaching either is refused by [`check`] rather than renamed
//! in part, which would break the conformance.

use zell::sema::index::{strip_type_args, Location, SymKey, SymbolId, SymbolKind as K};
use zell::sema::shapes::ShapeKind;
use zell::session::typegraph::TypeGraph;
use zell::session::Analysis;

/// A declaration that must keep the name of the method.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Member {
    /// A declaration in the project.
    Sym(SymbolId),
    /// A standard library method, named `io.Closer.Close`: no source to edit.
    Std(String),
    /// A declaration the type graph knows but the symbol index does not
    /// hold (a method of a generic type today): no name span to edit.
    Missing(String),
}

impl Member {
    /// The symbol of a project declaration.
    pub(crate) fn sym(&self) -> Option<SymbolId> {
        match self {
            Member::Sym(id) => Some(*id),
            Member::Std(_) | Member::Missing(_) => None,
        }
    }
}

/// The symbol declared at `l`.
fn at(a: &Analysis, l: Location) -> Option<SymbolId> {
    a.index.symbols.iter().find(|s| s.loc == Some(l)).map(|s| s.id)
}

/// The interface method `name` of the interface shape at `t`.
fn iface_method(a: &Analysis, g: &TypeGraph, t: u32, name: &str) -> Option<SymbolId> {
    let iface = &g.types.get(t as usize)?.name;
    let i = a.index.symbols.iter().find(|s| matches!(s.key, SymKey::Interface(_)) && strip_type_args(&s.full_name) == *iface)?.id;
    a.index.symbols.iter().find(|s| s.container == Some(i) && &*s.name == name && matches!(s.key, SymKey::IfaceMethod(..))).map(|s| s.id)
}

/// The declaration of method `name` in the method set of type `t`.
fn method(a: &Analysis, g: &TypeGraph, t: u32, name: &str) -> Option<SymbolId> {
    at(a, g.methods(t).into_iter().find(|m| &*m.name == name)?.loc?)
}

/// The declaration of method `name` of the shape at `t`: its symbol, or
/// (the standard library is not indexed) the name it has there.
fn decl(a: &Analysis, g: &TypeGraph, t: u32, name: &str) -> Option<Member> {
    let st = g.types.get(t as usize)?;
    let id = if st.kind == ShapeKind::Interface { iface_method(a, g, t, name) } else { method(a, g, t, name) };
    match id {
        Some(id) => Some(Member::Sym(id)),
        None if st.is_std => Some(Member::Std(format!("{}.{name}", st.name))),
        None => Some(Member::Missing(format!("{}.{name}", st.name))),
    }
}

fn enqueue(work: &mut Vec<u32>, seen: &mut Vec<u32>, t: u32) {
    if !seen.contains(&t) {
        seen.push(t);
        work.push(t);
    }
}

/// Adds `m` and queues the types whose relations to examine next: the
/// type declaring it, and every type promoting it from an embedded struct
/// (a struct may satisfy an interface only through the method of another,
/// embedded one).
fn add(a: &Analysis, g: &TypeGraph, work: &mut Vec<u32>, seen: &mut Vec<u32>, out: &mut Vec<Member>, m: Member) {
    if !out.contains(&m) {
        out.push(m.clone());
    }
    let Member::Sym(id) = m else { return };
    let s = a.index.symbol(id);
    if let Some(l) = s.loc {
        for t in 0..g.types.len() as u32 {
            if g.types[t as usize].embeds.is_empty() {
                continue;
            }
            if g.methods(t).into_iter().any(|x| x.loc == Some(l)) {
                enqueue(work, seen, t);
            }
        }
    }
    if let Some(t) = s.container.and_then(|c| g.find(&strip_type_args(&a.index.symbol(c).full_name))) {
        enqueue(work, seen, t);
    }
}

/// `sym` (a method or an interface method) and every declaration that must
/// keep its name; just `sym` for anything else.
pub(crate) fn of(a: &Analysis, sym: SymbolId) -> Vec<Member> {
    let s = a.index.symbol(sym);
    if s.kind != K::Method || !matches!(s.key, SymKey::Func(_) | SymKey::IfaceMethod(..)) {
        return vec![Member::Sym(sym)];
    }
    let g = &a.types;
    let name = &*s.name;
    let Some(owner) = s.container.and_then(|c| g.find(&strip_type_args(&a.index.symbol(c).full_name))) else { return vec![Member::Sym(sym)] };
    let mut out = Vec::new();
    let mut work = Vec::new();
    let mut seen = Vec::new();
    enqueue(&mut work, &mut seen, owner);
    add(a, g, &mut work, &mut seen, &mut out, Member::Sym(sym));
    while let Some(t) = work.pop() {
        let Some(shape) = g.types.get(t as usize) else { continue };
        if shape.kind == ShapeKind::Interface {
            // The implementations of the method, and the interfaces that
            // are subtypes of this one and declare it.
            for &sub in g.subtypes(t) {
                let Some(st) = g.types.get(sub as usize) else { continue };
                let has = if st.kind == ShapeKind::Interface {
                    st.methods.iter().any(|m| &*m.name == name)
                } else {
                    g.methods(sub).iter().any(|m| &*m.name == name)
                };
                if let Some(m) = has.then(|| decl(a, g, sub, name)).flatten() {
                    add(a, g, &mut work, &mut seen, &mut out, m);
                }
            }
        } else {
            // The interfaces the type satisfies that have the method.
            for &sup in g.supertypes(t) {
                let Some(ss) = g.types.get(sup as usize) else { continue };
                if ss.kind != ShapeKind::Interface || !ss.methods.iter().any(|m| &*m.name == name) {
                    continue;
                }
                if let Some(m) = decl(a, g, sup, name) {
                    add(a, g, &mut work, &mut seen, &mut out, m);
                }
            }
        }
    }
    out
}

/// Why the family of `sym` cannot be edited: a standard library method, a
/// member declared in a read-only dependency (`.zell/deps`), or a
/// declaration not in the project at all. `verb` completes "which cannot
/// be …" ("renamed", "changed").
pub(crate) fn check(a: &Analysis, sym: SymbolId, members: &[Member], verb: &str) -> Result<(), String> {
    let name = &*a.index.symbol(sym).name;
    for m in members {
        let id = match m {
            Member::Std(full) => return Err(format!("`{name}` is a method of `{full}` in the standard library, which cannot be {verb}")),
            Member::Missing(full) => return Err(format!("`{name}` must keep the name of `{full}`, which the symbol index does not hold (a method of a generic type), so it cannot be {verb}")),
            Member::Sym(id) => *id,
        };
        let s = a.index.symbol(id);
        let Some(l) = s.loc else {
            return Err(format!("`{name}` must keep the name of `{}`, which is not in this project", s.full_name));
        };
        if s.is_std {
            return Err(format!("`{name}` is a method of `{}` in the standard library, which cannot be {verb}", s.full_name));
        }
        if a.is_read_only(l.file) {
            return Err(format!("`{name}` is a method of `{}`, declared in a read-only dependency (.zell/deps), which cannot be {verb}", s.full_name));
        }
    }
    Ok(())
}
