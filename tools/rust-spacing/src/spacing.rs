//! Missing blank lines between definitions (S001) and around standalone
//! control flow (S002).

use quote::ToTokens;
use syn::visit::{self, Visit};
use syn::{Expr, ImplItem, Item, Stmt, TraitItem};

use crate::node::{self, Bounds};
use crate::source::Source;
use crate::trivia::{self, Gap};
use crate::{Error, Extent, Finding, Report, Rule, Skip, SkipReason, proximity};

/// What a sibling contributes to the spacing rules.
#[derive(Debug)]
enum Role {
    Definition(String),
    /// A complete standalone control statement, by keyword.
    Control(&'static str),
    Statement,
    /// The last expression of a block, without a semicolon.
    Tail,
    Other,
}

struct Sibling<'n> {
    role: Role,
    node: &'n dyn ToTokens,
}

struct Walker<'s> {
    source: &'s Source<'s>,
    report: Report,
    error: Option<Error>,
}

impl Walker<'_> {
    fn siblings(&mut self, siblings: &[Sibling<'_>]) {
        for pair in siblings.windows(2) {
            let [before, after] = pair else { continue };
            let Some(rule) = rule(&before.role, &after.role) else {
                continue;
            };

            let result = self.boundary(rule, before, after);
            self.record(result);
        }
    }

    fn boundary(&mut self, rule: Rule, before: &Sibling, after: &Sibling) -> Result<(), Error> {
        let source = self.source;

        let (Some(a), Some(b)) = (
            node::bounds(source, before.node)?,
            node::bounds(source, after.node)?,
        ) else {
            return Ok(());
        };

        let extent = Extent::Boundary {
            first: a.end.line,
            last: b.head.line,
        };

        match trivia::classify(source, a.end, b.start)? {
            Gap::Separated => {}
            Gap::Missing { line } => self.report.findings.push(Finding {
                rule,
                line,
                message: message(rule, (&before.role, &a), (&after.role, &b)),
                extent,
            }),
            Gap::Skip(reason) => self.report.skips.push(Skip {
                rule: Some(rule),
                reason,
                line: b.head.line,
                extent,
            }),
        }

        Ok(())
    }

    /// Records a node that `#[rustfmt::skip]` keeps as written. Rustfmt
    /// formats a foreign item despite the attribute, so foreign items have
    /// no such override.
    fn opaque(&mut self, node: &dyn ToTokens) {
        let result = node::bounds(self.source, node).map(|bounds| {
            if let Some(Bounds { start, head, end }) = bounds {
                self.report.skips.push(Skip {
                    rule: None,
                    reason: SkipReason::FormatSkip,
                    line: head.line,
                    extent: Extent::Region {
                        first: start.line,
                        last: end.line,
                    },
                });
            }
        });

        self.record(result);
    }

    fn items(&mut self, items: &[Item]) {
        let siblings: Vec<Sibling> = items
            .iter()
            .map(|item| Sibling {
                role: definition(item).map_or(Role::Other, Role::Definition),
                node: item,
            })
            .collect();

        self.siblings(&siblings);
        let result = proximity::module(self.source, items, &mut self.report);
        self.record(result);
    }

    fn statements(&mut self, stmts: &[Stmt]) {
        let last = stmts.len().saturating_sub(1);

        let siblings: Vec<Sibling> = stmts
            .iter()
            .enumerate()
            .map(|(at, stmt)| Sibling {
                role: statement(stmt, at == last),
                node: stmt,
            })
            .collect();

        self.siblings(&siblings);
    }

    fn record(&mut self, result: Result<(), Error>) {
        if let (Err(error), None) = (result, &self.error) {
            self.error = Some(error);
        }
    }
}

impl<'ast> Visit<'ast> for Walker<'_> {
    fn visit_file(&mut self, file: &'ast syn::File) {
        if node::format_skip(&file.attrs) {
            return self.opaque(file);
        }

        self.items(&file.items);
        visit::visit_file(self, file);
    }

    fn visit_item(&mut self, item: &'ast Item) {
        if node::format_skip(node::item_attrs(item)) {
            return self.opaque(item);
        }

        visit::visit_item(self, item);
    }

    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if let Some((_, items)) = &module.content {
            self.items(items);
        }

        visit::visit_item_mod(self, module);
    }

    fn visit_item_impl(&mut self, block: &'ast syn::ItemImpl) {
        let siblings: Vec<Sibling> = block
            .items
            .iter()
            .map(|item| Sibling {
                role: match item {
                    ImplItem::Fn(method) => Role::Definition(format!("fn {}", method.sig.ident)),
                    _ => Role::Other,
                },
                node: item,
            })
            .collect();

        self.siblings(&siblings);
        visit::visit_item_impl(self, block);
    }

    fn visit_item_trait(&mut self, block: &'ast syn::ItemTrait) {
        let siblings: Vec<Sibling> = block
            .items
            .iter()
            .map(|item| Sibling {
                role: match item {
                    TraitItem::Fn(method) if method.default.is_some() => {
                        Role::Definition(format!("fn {}", method.sig.ident))
                    }
                    _ => Role::Other,
                },
                node: item,
            })
            .collect();

        self.siblings(&siblings);
        visit::visit_item_trait(self, block);
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if node::format_skip(node::impl_item_attrs(item)) {
            return self.opaque(item);
        }

        visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        if node::format_skip(node::trait_item_attrs(item)) {
            return self.opaque(item);
        }

        visit::visit_trait_item(self, item);
    }

    /// A discriminant can hold a block.
    fn visit_variant(&mut self, variant: &'ast syn::Variant) {
        if node::format_skip(&variant.attrs) {
            return self.opaque(variant);
        }

        visit::visit_variant(self, variant);
    }

    /// An array length in the field's type can hold a block.
    fn visit_field(&mut self, field: &'ast syn::Field) {
        if node::format_skip(&field.attrs) {
            return self.opaque(field);
        }

        visit::visit_field(self, field);
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        if node::format_skip(&local.attrs) {
            return self.opaque(local);
        }

        visit::visit_local(self, local);
    }

    /// The macro body is a single token either way. The region is counted
    /// like any other that rustfmt keeps as written.
    fn visit_stmt_macro(&mut self, statement: &'ast syn::StmtMacro) {
        if node::format_skip(&statement.attrs) {
            return self.opaque(statement);
        }

        visit::visit_stmt_macro(self, statement);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if node::format_skip(node::expr_attrs(expr)) {
            return self.opaque(expr);
        }

        visit::visit_expr(self, expr);
    }

    fn visit_field_value(&mut self, field: &'ast syn::FieldValue) {
        if node::format_skip(&field.attrs) {
            return self.opaque(field);
        }

        visit::visit_field_value(self, field);
    }

    fn visit_arm(&mut self, arm: &'ast syn::Arm) {
        if node::format_skip(&arm.attrs) {
            return self.opaque(arm);
        }

        visit::visit_arm(self, arm);
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.statements(&block.stmts);
        visit::visit_block(self, block);
    }
}

/// Walks every item list and statement block in `file`.
pub(crate) fn walk(source: &Source, file: &syn::File) -> Result<Report, Error> {
    let mut walker = Walker {
        source,
        report: Report::default(),
        error: None,
    };

    walker.visit_file(file);

    match walker.error {
        Some(error) => Err(error),
        None => Ok(walker.report),
    }
}

/// The rule that requires a blank line between two siblings, if any.
fn rule(before: &Role, after: &Role) -> Option<Rule> {
    match (before, after) {
        (Role::Definition(_), Role::Definition(_)) => Some(Rule::S001),
        (Role::Control(_), _) | (_, Role::Control(_)) => Some(Rule::S002),
        _ => None,
    }
}

fn definition(item: &Item) -> Option<String> {
    match item {
        Item::Fn(_) | Item::Struct(_) | Item::Enum(_) | Item::Trait(_) | Item::Impl(_) => {
            Some(node::item_label(item))
        }
        _ => None,
    }
}

/// Control flow counts only as a whole statement. As a tail, an initializer,
/// a value, an argument, a match arm or part of a chain it is an expression.
fn statement(stmt: &Stmt, last: bool) -> Role {
    match stmt {
        Stmt::Expr(_, None) if last => Role::Tail,
        Stmt::Expr(Expr::If(_), _) => Role::Control("if"),
        Stmt::Expr(Expr::Match(_), _) => Role::Control("match"),
        Stmt::Expr(Expr::ForLoop(_), _) => Role::Control("for"),
        Stmt::Expr(Expr::While(_), _) => Role::Control("while"),
        Stmt::Expr(Expr::Loop(_), _) => Role::Control("loop"),
        Stmt::Item(item) => definition(item).map_or(Role::Statement, Role::Definition),
        _ => Role::Statement,
    }
}

fn message(rule: Rule, before: (&Role, &Bounds), after: (&Role, &Bounds)) -> String {
    let ends = before.1.end.line;
    let head = after.1.head.line;

    match (rule, before.0, after.0) {
        (Rule::S001, Role::Definition(a), Role::Definition(b)) => {
            format!("blank line needed above: separate `{b}` from `{a}` ending on line {ends}")
        }
        (_, Role::Control(a), Role::Control(b)) => format!(
            "blank line needed above: separate the standalone `{b}` on line {head} \
             from the standalone `{a}` ending on line {ends}"
        ),
        (_, Role::Control(a), later) => format!(
            "blank line needed above: separate the {} on line {head} \
             from the standalone `{a}` ending on line {ends}",
            noun(later)
        ),
        (_, earlier, Role::Control(b)) => format!(
            "blank line needed above: separate the standalone `{b}` on line {head} \
             from the {} ending on line {ends}",
            noun(earlier)
        ),
        _ => format!("blank line needed above line {head}"),
    }
}

fn noun(role: &Role) -> &'static str {
    match role {
        Role::Tail => "tail expression",
        _ => "statement",
    }
}
