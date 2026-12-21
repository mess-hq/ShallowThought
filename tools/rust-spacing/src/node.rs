//! Positions, attributes and names of parsed nodes.

use proc_macro2::{Delimiter, Span, TokenTree};
use quote::ToTokens;
use syn::{Attribute, Expr, ImplItem, Item, ItemImpl, TraitItem, Type};

use crate::Error;
use crate::source::Source;
use crate::trivia::Pos;

/// Where a node starts, where its first token after outer attributes sits
/// and where it ends. Documentation comments are outer attributes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub(crate) start: Pos,
    pub(crate) head: Pos,
    pub(crate) end: Pos,
}

/// The bounds of `node`, checked against the source's own line table so a
/// shifted offset fails loudly instead of producing a wrong fix.
pub(crate) fn bounds(source: &Source, node: &dyn ToTokens) -> Result<Option<Bounds>, Error> {
    let tokens: Vec<TokenTree> = node.to_token_stream().into_iter().collect();

    let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
        return Ok(None);
    };

    let head = tokens
        .chunks(2)
        .find(|pair| !is_outer_attribute(pair))
        .map_or(first, |pair| &pair[0]);

    let bounds = Bounds {
        start: start(source, first.span())?,
        head: start(source, head.span())?,
        end: end(source, last.span())?,
    };

    Ok(Some(bounds))
}

fn is_outer_attribute(pair: &[TokenTree]) -> bool {
    match pair {
        [TokenTree::Punct(pound), TokenTree::Group(group)] => {
            pound.as_char() == '#' && group.delimiter() == Delimiter::Bracket
        }
        _ => false,
    }
}

fn start(source: &Source, span: Span) -> Result<Pos, Error> {
    let pos = Pos {
        line: span.start().line,
        byte: span.byte_range().start,
    };
    verify(source, pos, pos.byte)
}

fn end(source: &Source, span: Span) -> Result<Pos, Error> {
    let range = span.byte_range();
    let pos = Pos {
        line: span.end().line,
        byte: range.end,
    };
    verify(source, pos, range.end.saturating_sub(1).max(range.start))
}

/// The parser and the line table must agree on the line holding `byte`.
fn verify(source: &Source, pos: Pos, byte: usize) -> Result<Pos, Error> {
    if pos.byte <= source.text.len() && source.line_of(byte) == pos.line {
        Ok(pos)
    } else {
        Err(Error::Invariant {
            line: pos.line,
            detail: format!("parser offset {} disagrees with its line", pos.byte),
        })
    }
}

pub(crate) fn format_skip(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let segments: Vec<String> = attr
            .path()
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        segments == ["rustfmt", "skip"]
    })
}

pub(crate) fn conditional(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("cfg"))
}

pub(crate) fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::ExternCrate(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::ForeignMod(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Macro(item) => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::TraitAlias(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        _ => &[],
    }
}

pub(crate) fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(item) => &item.attrs,
        ImplItem::Fn(item) => &item.attrs,
        ImplItem::Macro(item) => &item.attrs,
        ImplItem::Type(item) => &item.attrs,
        _ => &[],
    }
}

pub(crate) fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(item) => &item.attrs,
        TraitItem::Fn(item) => &item.attrs,
        TraitItem::Macro(item) => &item.attrs,
        TraitItem::Type(item) => &item.attrs,
        _ => &[],
    }
}

/// Attributes of any expression. Any of them can contain a closure or block,
/// such as a call argument or a struct literal field.
///
/// The parser, like rustc, puts a statement's attributes on its outermost
/// call or method call, but on the left operand of an assignment, binary
/// operation or cast. Rustfmt skips exactly that expression.
pub(crate) fn expr_attrs(expr: &Expr) -> &[Attribute] {
    match expr {
        Expr::Array(expr) => &expr.attrs,
        Expr::Assign(expr) => &expr.attrs,
        Expr::Async(expr) => &expr.attrs,
        Expr::Await(expr) => &expr.attrs,
        Expr::Binary(expr) => &expr.attrs,
        Expr::Block(expr) => &expr.attrs,
        Expr::Break(expr) => &expr.attrs,
        Expr::Call(expr) => &expr.attrs,
        Expr::Cast(expr) => &expr.attrs,
        Expr::Closure(expr) => &expr.attrs,
        Expr::Const(expr) => &expr.attrs,
        Expr::Continue(expr) => &expr.attrs,
        Expr::Field(expr) => &expr.attrs,
        Expr::ForLoop(expr) => &expr.attrs,
        Expr::Group(expr) => &expr.attrs,
        Expr::If(expr) => &expr.attrs,
        Expr::Index(expr) => &expr.attrs,
        Expr::Infer(expr) => &expr.attrs,
        Expr::Let(expr) => &expr.attrs,
        Expr::Lit(expr) => &expr.attrs,
        Expr::Loop(expr) => &expr.attrs,
        Expr::Macro(expr) => &expr.attrs,
        Expr::Match(expr) => &expr.attrs,
        Expr::MethodCall(expr) => &expr.attrs,
        Expr::Paren(expr) => &expr.attrs,
        Expr::Path(expr) => &expr.attrs,
        Expr::Range(expr) => &expr.attrs,
        Expr::RawAddr(expr) => &expr.attrs,
        Expr::Reference(expr) => &expr.attrs,
        Expr::Repeat(expr) => &expr.attrs,
        Expr::Return(expr) => &expr.attrs,
        Expr::Struct(expr) => &expr.attrs,
        Expr::Try(expr) => &expr.attrs,
        Expr::TryBlock(expr) => &expr.attrs,
        Expr::Tuple(expr) => &expr.attrs,
        Expr::Unary(expr) => &expr.attrs,
        Expr::Unsafe(expr) => &expr.attrs,
        Expr::While(expr) => &expr.attrs,
        Expr::Yield(expr) => &expr.attrs,
        // Verbatim tokens have no attributes, and `Expr` is non-exhaustive.
        _ => &[],
    }
}

/// A short name such as `fn render`, `struct Report` or `impl Display for Report`.
pub(crate) fn item_label(item: &Item) -> String {
    match item {
        Item::Const(item) => format!("const {}", item.ident),
        Item::Enum(item) => format!("enum {}", item.ident),
        Item::ExternCrate(item) => format!("extern crate {}", item.ident),
        Item::Fn(item) => format!("fn {}", item.sig.ident),
        Item::ForeignMod(_) => "extern block".into(),
        Item::Impl(item) => impl_label(item),
        Item::Macro(item) => match (&item.ident, item.mac.path.segments.last()) {
            (Some(ident), _) => format!("macro_rules! {ident}"),
            (None, Some(segment)) => format!("{}!", segment.ident),
            (None, None) => "macro".into(),
        },
        Item::Mod(item) => format!("mod {}", item.ident),
        Item::Static(item) => format!("static {}", item.ident),
        Item::Struct(item) => format!("struct {}", item.ident),
        Item::Trait(item) => format!("trait {}", item.ident),
        Item::TraitAlias(item) => format!("trait {}", item.ident),
        Item::Type(item) => format!("type {}", item.ident),
        Item::Union(item) => format!("union {}", item.ident),
        Item::Use(_) => "use declaration".into(),
        _ => "item".into(),
    }
}

pub(crate) fn impl_label(item: &ItemImpl) -> String {
    let target = type_name(&item.self_ty);

    match &item.trait_ {
        Some((path, _)) => match path.segments.last() {
            Some(segment) => format!("impl {} for {target}", segment.ident),
            None => format!("impl {target}"),
        },
        None => format!("impl {target}"),
    }
}

fn type_name(ty: &Type) -> String {
    match ty {
        Type::Path(path) => match path.path.segments.last() {
            Some(segment) => segment.ident.to_string(),
            None => ty.to_token_stream().to_string(),
        },
        Type::Reference(reference) => format!("&{}", type_name(&reference.elem)),
        _ => ty.to_token_stream().to_string(),
    }
}
