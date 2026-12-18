//! CaperQL — Caper's search query parser & typo suggestion engine.
//!
//! Supports:
//! - Inline filters: `from:@ron`, `from:me`, `from:"Leslie Knope"`, `in:#general`, `in:dms`,
//!   `with:@alice`, `to:@alice`, `mentions:@alice`, `mentions:me`, `has:image`, `has:voice`,
//!   `type:pdf`, `is:pinned`, `is:thread`, `pinned:true`, `author:bot`,
//!   `before:2026-12-01`, `after:yesterday`, `on:today`, `during:january`, `during:2026`.
//! - Grouped filter values: `from:(ron OR leslie)`, `in:(#general OR #design)`,
//!   `has:(image OR video)`, `mentions:(alice, bob)`.
//! - Negation & exclusions: `-from:jerry`, `NOT from:jerry`, `-has:emoji`,
//!   `-in:#random`, `-from:(jerry OR kramer)`, `-waffles`, `-"exact phrase"`.
//! - Boolean expressions & parentheses: `(from:ron OR from:leslie) has:voice`,
//!   `(waffles OR bacon) -from:ben`, `waffles AND bacon`, `from:ron AND has:voice`.
//! - Exact phrases (`"marine biologist"`), prefix wildcards (`waffl*`), and preserved URLs.
//! - Typo detection (`form:ron` -> `from:ron`, `has:vidoe` -> `has:video`).

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FilterPredicate {
    From(String),
    InChannel(String),
    Mentions(String),
    Has(String),
    AuthorType(String),
    Pinned(bool),
    InThread(bool),
    After(DateTime<Utc>),
    Before(DateTime<Utc>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FilterExpr {
    And(Vec<FilterExpr>),
    Or(Vec<FilterExpr>),
    Not(Box<FilterExpr>),
    Predicate(FilterPredicate),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QueryCorrection {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DidYouMean {
    pub query: String,
    pub corrections: Vec<QueryCorrection>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedQuery {
    /// Positive free-text search terms left after extracting filter tokens.
    pub text: String,
    /// Positive exact phrases (`"marine biologist"`) enforced as contiguous case-insensitive matches.
    pub exact_phrases: Vec<String>,
    /// Explicitly AND-required terms (`waffles AND bacon`) that must all appear in the hit.
    pub required_terms: Vec<String>,
    /// Prefix wildcard terms (`waffl*`, `chees*`) matched against word starts.
    pub prefix_terms: Vec<String>,
    /// Negative free-text terms (`-waffles`, `-"exact phrase"`).
    pub exclude_terms: Vec<String>,
    /// Positive text OR-groups (`(waffles OR bacon)` -> `[["waffles", "bacon"]]`).
    pub text_or_groups: Vec<Vec<String>>,
    /// Full boolean filter AST (handles `AND`, `OR`, `NOT`, parentheses, and grouped values).
    pub filter_expr: Option<FilterExpr>,
    /// All positive `from:` selectors referenced anywhere in the query (for batch user resolution).
    pub from: Vec<String>,
    /// All negated `from:` selectors (`-from:jerry`).
    pub exclude_from: Vec<String>,
    /// All positive `in:` channel selectors.
    pub in_channels: Vec<String>,
    /// All negated `in:` channel selectors (`-in:#random`).
    pub exclude_in_channels: Vec<String>,
    /// All positive `mentions:` selectors.
    pub mentions: Vec<String>,
    /// All negated `mentions:` selectors.
    pub exclude_mentions: Vec<String>,
    /// All positive `has:` tags (for backward compatibility & inspection).
    pub has: Vec<String>,
    /// All negated `has:` tags.
    pub exclude_has: Vec<String>,
    /// Author types: `user`, `guest`, `bot`.
    pub author_types: Vec<String>,
    pub pinned: Option<bool>,
    pub in_thread: Option<bool>,
    pub after: Option<DateTime<Utc>>,
    pub before: Option<DateTime<Utc>>,
    /// Suggested typo fix (`form:ron` -> `from:ron`, `has:vidoe` -> `has:video`).
    pub did_you_mean: Option<DidYouMean>,
}

impl ParsedQuery {
    pub(crate) fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
            && self.exact_phrases.is_empty()
            && self.required_terms.is_empty()
            && self.prefix_terms.is_empty()
            && self.exclude_terms.is_empty()
            && self.text_or_groups.is_empty()
            && self.filter_expr.is_none()
            && self.from.is_empty()
            && self.exclude_from.is_empty()
            && self.in_channels.is_empty()
            && self.exclude_in_channels.is_empty()
            && self.mentions.is_empty()
            && self.exclude_mentions.is_empty()
            && self.has.is_empty()
            && self.exclude_has.is_empty()
            && self.author_types.is_empty()
            && self.pinned.is_none()
            && self.in_thread.is_none()
            && self.after.is_none()
            && self.before.is_none()
    }

    pub(crate) fn has_text_post_filters(&self) -> bool {
        !self.exact_phrases.is_empty()
            || !self.required_terms.is_empty()
            || !self.prefix_terms.is_empty()
            || !self.exclude_terms.is_empty()
            || !self.text_or_groups.is_empty()
    }

    /// Collects every `from:` selector (positive or negated) for batch DB user resolution.
    pub(crate) fn all_from_selectors(&self) -> Vec<String> {
        let mut all = Vec::new();
        for s in &self.from {
            push_unique(&mut all, s);
        }
        for s in &self.exclude_from {
            push_unique(&mut all, s);
        }
        if let Some(expr) = &self.filter_expr {
            collect_expr_selectors(expr, &mut all, true);
        }
        all
    }

    /// Collects every `mentions:` selector (positive or negated) for batch DB user resolution.
    pub(crate) fn all_mention_selectors(&self) -> Vec<String> {
        let mut all = Vec::new();
        for s in &self.mentions {
            push_unique(&mut all, s);
        }
        for s in &self.exclude_mentions {
            push_unique(&mut all, s);
        }
        if let Some(expr) = &self.filter_expr {
            collect_expr_selectors(expr, &mut all, false);
        }
        all
    }

    /// Whether the query references any DM `in:` selector (e.g. `in:dms`, `in:@alice`).
    pub(crate) fn has_dm_in_selector(&self, check: fn(&str) -> bool) -> bool {
        self.in_channels.iter().any(|s| check(s))
            || self.exclude_in_channels.iter().any(|s| check(s))
    }

    /// Adds a predicate to the top-level AND `filter_expr` (used when merging explicit popover params).
    pub(crate) fn push_filter_expr(&mut self, expr: FilterExpr) {
        self.filter_expr = match self.filter_expr.take() {
            None => Some(expr),
            Some(FilterExpr::And(mut items)) => {
                items.push(expr);
                Some(FilterExpr::And(items))
            }
            Some(existing) => Some(FilterExpr::And(vec![existing, expr])),
        };
    }
}

fn collect_expr_selectors(expr: &FilterExpr, out: &mut Vec<String>, is_from: bool) {
    match expr {
        FilterExpr::And(items) | FilterExpr::Or(items) => {
            for item in items {
                collect_expr_selectors(item, out, is_from);
            }
        }
        FilterExpr::Not(inner) => collect_expr_selectors(inner, out, is_from),
        FilterExpr::Predicate(FilterPredicate::From(v)) if is_from => push_unique(out, v),
        FilterExpr::Predicate(FilterPredicate::Mentions(v)) if !is_from => push_unique(out, v),
        FilterExpr::Predicate(_) => {}
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TokenKind {
    LParen,
    RParen,
    And,
    Or,
    Not,
    Minus,
    Word {
        raw: String,
        quoted: bool,
        start: usize,
        end: usize,
    },
    FieldGroup {
        negated: bool,
        key: String,
        values_raw: String,
        start: usize,
        end: usize,
    },
}

fn tokenize(input: &str) -> Vec<TokenKind> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut out = Vec::new();

    while i < len {
        // Skip whitespace
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }

        let start = i;
        let ch = bytes[i] as char;

        if ch == '(' {
            out.push(TokenKind::LParen);
            i += 1;
            continue;
        }
        if ch == ')' {
            out.push(TokenKind::RParen);
            i += 1;
            continue;
        }

        // Standalone negation before a parenthesized group: `-(...)`
        if ch == '-' && i + 1 < len && bytes[i + 1] == b'(' {
            out.push(TokenKind::Minus);
            i += 1;
            continue;
        }

        // Quoted phrase: `"marine biologist"` or `-"marine biologist"`
        if ch == '"' || (ch == '-' && i + 1 < len && bytes[i + 1] == b'"') {
            if ch == '-' {
                out.push(TokenKind::Minus);
                i += 1;
            }
            let q_start = i;
            i += 1; // opening quote
            while i < len && bytes[i] != b'"' {
                i += 1;
            }
            if i < len && bytes[i] == b'"' {
                i += 1;
            }
            out.push(TokenKind::Word {
                raw: input[q_start..i].to_owned(),
                quoted: true,
                start: q_start,
                end: i,
            });
            continue;
        }

        // Scan word / filter token, keeping quoted value or parenthesized field list intact
        let mut in_quotes = false;
        while i < len {
            let b = bytes[i];
            if b == b'"' {
                in_quotes = !in_quotes;
                i += 1;
                continue;
            }
            if !in_quotes {
                // Detect `field:(...)` or `-field:(...)`
                if b == b'(' && i > start && bytes[i - 1] == b':' {
                    let prefix = &input[start..i - 1];
                    let (negated, key) = match prefix.strip_prefix('-') {
                        Some(k) => (true, k),
                        None => (false, prefix),
                    };
                    if !key.is_empty()
                        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        && !is_url_scheme(key)
                    {
                        let group_start = i + 1;
                        let mut depth = 1usize;
                        let mut g_quotes = false;
                        i += 1;
                        while i < len && depth > 0 {
                            let gb = bytes[i];
                            if gb == b'"' {
                                g_quotes = !g_quotes;
                            } else if !g_quotes {
                                if gb == b'(' {
                                    depth += 1;
                                } else if gb == b')' {
                                    depth -= 1;
                                }
                            }
                            i += 1;
                        }
                        let group_end = if depth == 0 { i - 1 } else { i };
                        out.push(TokenKind::FieldGroup {
                            negated,
                            key: key.to_owned(),
                            values_raw: input[group_start..group_end].to_owned(),
                            start,
                            end: i,
                        });
                        break;
                    }
                }
                if b.is_ascii_whitespace() || b == b'(' || b == b')' {
                    break;
                }
            }
            i += 1;
        }

        if matches!(out.last(), Some(TokenKind::FieldGroup { end, .. }) if *end == i) {
            continue;
        }

        let raw = &input[start..i];
        match raw {
            "AND" | "&&" => out.push(TokenKind::And),
            "OR" | "||" => out.push(TokenKind::Or),
            "NOT" => out.push(TokenKind::Not),
            "-" => out.push(TokenKind::Minus),
            _ => out.push(TokenKind::Word {
                raw: raw.to_owned(),
                quoted: false,
                start,
                end: i,
            }),
        }
    }

    out
}

#[derive(Clone, Debug)]
enum AstNode {
    And { items: Vec<AstNode>, explicit: bool },
    Or(Vec<AstNode>),
    Not(Box<AstNode>),
    Filter(FilterExpr),
    Text { raw: String, quoted: bool },
}

struct Parser<'a> {
    raw: &'a str,
    tokens: Vec<TokenKind>,
    pos: usize,
    corrections: Vec<(usize, usize, String, String)>,
}

impl<'a> Parser<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            raw,
            tokens: tokenize(raw),
            pos: 0,
            corrections: Vec::new(),
        }
    }

    fn peek(&self) -> Option<&TokenKind> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<TokenKind> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn parse_expr(&mut self) -> Option<AstNode> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Option<AstNode> {
        let mut left = self.parse_and()?;
        let mut items = vec![left];
        while matches!(self.peek(), Some(TokenKind::Or)) {
            self.next();
            if let Some(right) = self.parse_and() {
                items.push(right);
            }
        }
        if items.len() == 1 {
            left = items.pop().unwrap();
            Some(left)
        } else {
            Some(AstNode::Or(items))
        }
    }

    fn parse_and(&mut self) -> Option<AstNode> {
        let mut items = Vec::new();
        let mut explicit = false;
        while let Some(tok) = self.peek() {
            if matches!(tok, TokenKind::RParen | TokenKind::Or) {
                break;
            }
            if matches!(tok, TokenKind::And) {
                explicit = true;
                self.next();
                continue;
            }
            if let Some(node) = self.parse_unary() {
                items.push(node);
            } else {
                break;
            }
        }
        if items.is_empty() {
            None
        } else if items.len() == 1 {
            Some(items.pop().unwrap())
        } else {
            Some(AstNode::And { items, explicit })
        }
    }

    fn parse_unary(&mut self) -> Option<AstNode> {
        if matches!(self.peek(), Some(TokenKind::Not | TokenKind::Minus)) {
            self.next();
            let inner = self.parse_unary()?;
            return Some(AstNode::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Option<AstNode> {
        match self.next()? {
            TokenKind::LParen => {
                let inner = self.parse_expr();
                if matches!(self.peek(), Some(TokenKind::RParen)) {
                    self.next();
                }
                inner
            }
            TokenKind::RParen
            | TokenKind::And
            | TokenKind::Or
            | TokenKind::Not
            | TokenKind::Minus => None,
            TokenKind::FieldGroup {
                negated,
                key,
                values_raw,
                start,
                end,
            } => {
                let values = parse_group_values(&values_raw);
                if values.is_empty() {
                    return None;
                }
                if let Some(expr) = self.build_field_group_expr(&key, &values, start, end, negated)
                {
                    let node = AstNode::Filter(expr);
                    return Some(if negated {
                        AstNode::Not(Box::new(node))
                    } else {
                        node
                    });
                }
                // Check for misspelled filter key like `form:(ron OR leslie)`
                if let Some(suggested_key) = suggest_filter_key(&key) {
                    let prefix = if negated { "-" } else { "" };
                    let from_str = self.raw[start..end].to_owned();
                    let to_str = format!("{prefix}{suggested_key}:({values_raw})");
                    self.corrections.push((start, end, from_str, to_str));
                }
                Some(AstNode::Text {
                    raw: self.raw[start..end].to_owned(),
                    quoted: false,
                })
            }
            TokenKind::Word {
                raw,
                quoted,
                start,
                end,
            } => {
                if quoted {
                    return Some(AstNode::Text { raw, quoted: true });
                }
                let (negated, body) = match raw.strip_prefix('-') {
                    Some(rest) if !rest.is_empty() => (true, rest),
                    _ => (false, raw.as_str()),
                };

                if let Some((key, value)) = split_filter_token(body) {
                    let cleaned = unquote(value).trim();
                    if cleaned.is_empty() {
                        return None;
                    }
                    if let Some(expr) = self.build_single_filter(key, cleaned, start, end, negated)
                    {
                        let node = AstNode::Filter(expr);
                        return Some(if negated {
                            AstNode::Not(Box::new(node))
                        } else {
                            node
                        });
                    }
                    // Typo hint for misspelled filter key like `form:ron` or `hsa:video`
                    if let Some(suggested_key) = suggest_filter_key(key) {
                        let prefix = if negated { "-" } else { "" };
                        let from_str = raw.clone();
                        let to_str = format!("{prefix}{suggested_key}:{value}");
                        self.corrections.push((start, end, from_str, to_str));
                    }
                }

                if negated {
                    Some(AstNode::Not(Box::new(AstNode::Text {
                        raw: body.to_owned(),
                        quoted: false,
                    })))
                } else {
                    Some(AstNode::Text { raw, quoted: false })
                }
            }
        }
    }

    fn build_field_group_expr(
        &mut self,
        key: &str,
        values: &[String],
        start: usize,
        end: usize,
        negated: bool,
    ) -> Option<FilterExpr> {
        let mut exprs = Vec::new();
        for val in values {
            if let Some(expr) = self.build_single_filter(key, val, start, end, negated) {
                exprs.push(expr);
            }
        }
        if exprs.is_empty() {
            None
        } else if exprs.len() == 1 {
            Some(exprs.pop().unwrap())
        } else {
            Some(FilterExpr::Or(exprs))
        }
    }

    fn build_single_filter(
        &mut self,
        key: &str,
        cleaned: &str,
        start: usize,
        end: usize,
        negated: bool,
    ) -> Option<FilterExpr> {
        let key_lower = key.to_ascii_lowercase();
        let val_lower = cleaned.to_ascii_lowercase();
        match key_lower.as_str() {
            "from" | "author"
                if !matches!(val_lower.as_str(), "user" | "guest" | "bot" | "webhook")
                    || key_lower == "from" =>
            {
                let target = cleaned.trim_start_matches('@').trim();
                if target.is_empty() {
                    return None;
                }
                Some(FilterExpr::Predicate(FilterPredicate::From(
                    target.to_owned(),
                )))
            }
            "author" | "author_type" | "authortype" => {
                if let Some(norm) = normalize_author_type(cleaned) {
                    Some(FilterExpr::Predicate(FilterPredicate::AuthorType(
                        norm.to_owned(),
                    )))
                } else {
                    if let Some(suggested) =
                        suggest_from_list(cleaned, &["user", "guest", "bot"], 1)
                    {
                        let prefix = if negated { "-" } else { "" };
                        self.corrections.push((
                            start,
                            end,
                            self.raw[start..end].to_owned(),
                            format!("{prefix}author:{suggested}"),
                        ));
                    }
                    None
                }
            }
            "in" | "channel" => {
                if val_lower == "thread" || val_lower == "threads" {
                    Some(FilterExpr::Predicate(FilterPredicate::InThread(true)))
                } else {
                    let target = cleaned.trim_start_matches('#').trim();
                    if target.is_empty() {
                        return None;
                    }
                    Some(FilterExpr::Predicate(FilterPredicate::InChannel(
                        target.to_owned(),
                    )))
                }
            }
            "with" | "to" => {
                let target = cleaned.trim_start_matches('@').trim();
                if target.is_empty() {
                    return None;
                }
                if key_lower == "to" && target.eq_ignore_ascii_case("me") {
                    Some(FilterExpr::Predicate(FilterPredicate::Mentions(
                        "me".to_owned(),
                    )))
                } else {
                    Some(FilterExpr::Predicate(FilterPredicate::InChannel(format!(
                        "@{target}"
                    ))))
                }
            }
            "mentions" | "mention" => {
                let target = cleaned.trim_start_matches('@').trim();
                if target.is_empty() {
                    return None;
                }
                Some(FilterExpr::Predicate(FilterPredicate::Mentions(
                    target.to_owned(),
                )))
            }
            "has" | "type" | "filetype" => {
                if let Some(norm) = normalize_has(cleaned) {
                    Some(FilterExpr::Predicate(FilterPredicate::Has(norm.to_owned())))
                } else {
                    if let Some(suggested) = suggest_has_value(cleaned) {
                        let prefix = if negated { "-" } else { "" };
                        self.corrections.push((
                            start,
                            end,
                            self.raw[start..end].to_owned(),
                            format!("{prefix}{key_lower}:{suggested}"),
                        ));
                    }
                    None
                }
            }
            "pinned" => match val_lower.as_str() {
                "true" | "yes" | "1" => Some(FilterExpr::Predicate(FilterPredicate::Pinned(true))),
                "false" | "no" | "0" => Some(FilterExpr::Predicate(FilterPredicate::Pinned(false))),
                _ => {
                    if let Some(suggested) = suggest_from_list(cleaned, &["true", "false"], 1) {
                        let prefix = if negated { "-" } else { "" };
                        self.corrections.push((
                            start,
                            end,
                            self.raw[start..end].to_owned(),
                            format!("{prefix}pinned:{suggested}"),
                        ));
                    }
                    None
                }
            },
            "is" => match val_lower.as_str() {
                "pinned" | "pin" => Some(FilterExpr::Predicate(FilterPredicate::Pinned(true))),
                "unpinned" => Some(FilterExpr::Predicate(FilterPredicate::Pinned(false))),
                "thread" | "threads" => {
                    Some(FilterExpr::Predicate(FilterPredicate::InThread(true)))
                }
                _ => {
                    if let Some(suggested) =
                        suggest_from_list(cleaned, &["pinned", "unpinned", "thread"], 2)
                    {
                        let prefix = if negated { "-" } else { "" };
                        self.corrections.push((
                            start,
                            end,
                            self.raw[start..end].to_owned(),
                            format!("{prefix}is:{suggested}"),
                        ));
                    }
                    None
                }
            },
            "before" => parse_date_bound(cleaned, false)
                .map(|dt| FilterExpr::Predicate(FilterPredicate::Before(dt))),
            "after" => parse_date_bound(cleaned, true)
                .map(|dt| FilterExpr::Predicate(FilterPredicate::After(dt))),
            "during" | "on" => parse_during(cleaned).map(|(s, e)| {
                FilterExpr::And(vec![
                    FilterExpr::Predicate(FilterPredicate::After(s)),
                    FilterExpr::Predicate(FilterPredicate::Before(e)),
                ])
            }),
            _ => None,
        }
    }
}

fn parse_group_values(raw: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            ',' | '|' if !in_quotes => {
                push_group_item(&mut values, &mut current);
            }
            c if c.is_whitespace() && !in_quotes => {
                push_group_item(&mut values, &mut current);
            }
            c => current.push(c),
        }
    }
    push_group_item(&mut values, &mut current);
    values
}

fn push_group_item(values: &mut Vec<String>, current: &mut String) {
    let item = std::mem::take(current);
    let trimmed = unquote(item.trim()).trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("or")
        || trimmed.eq_ignore_ascii_case("and")
    {
        return;
    }
    push_unique(values, trimmed);
}

pub(crate) fn parse_inline(raw: &str) -> ParsedQuery {
    let mut parser = Parser::new(raw);
    let ast = parser.parse_expr();

    let mut out = ParsedQuery::default();
    let mut free_tokens = Vec::new();

    if let Some(node) = ast {
        let filter_expr = extract_ast(&node, false, &mut out, &mut free_tokens);
        out.filter_expr = filter_expr;
    }

    out.text = free_tokens.join(" ").trim().to_owned();
    out.did_you_mean = build_did_you_mean(raw, &parser.corrections);
    out
}

fn extract_ast(
    node: &AstNode,
    negated: bool,
    out: &mut ParsedQuery,
    free_tokens: &mut Vec<String>,
) -> Option<FilterExpr> {
    match node {
        AstNode::Text { raw, quoted } => {
            let cleaned = unquote(raw).trim();
            if cleaned.is_empty() {
                return None;
            }
            if negated {
                push_unique(&mut out.exclude_terms, cleaned);
            } else if *quoted {
                push_unique(&mut out.exact_phrases, cleaned);
                free_tokens.push(raw.clone());
            } else if let Some(prefix) = parse_prefix_wildcard(cleaned) {
                push_unique(&mut out.prefix_terms, prefix);
                free_tokens.push(prefix.to_owned());
            } else {
                free_tokens.push(raw.clone());
            }
            None
        }
        AstNode::Filter(expr) => {
            record_flat_summary(expr, negated, out);
            Some(if negated {
                FilterExpr::Not(Box::new(expr.clone()))
            } else {
                expr.clone()
            })
        }
        AstNode::Not(inner) => extract_ast(inner, !negated, out, free_tokens),
        AstNode::And { items, explicit } => {
            let mut filter_children = Vec::new();
            for child in items {
                if *explicit
                    && !negated
                    && let AstNode::Text { raw, quoted } = child
                {
                    let cleaned = unquote(raw).trim();
                    if !cleaned.is_empty() && !quoted && parse_prefix_wildcard(cleaned).is_none() {
                        push_unique(&mut out.required_terms, cleaned);
                    }
                }
                if let Some(f) = extract_ast(child, negated, out, free_tokens) {
                    filter_children.push(f);
                }
            }
            combine_exprs(filter_children, !negated)
        }
        AstNode::Or(children) => {
            // Check if this OR is purely text alternatives like `(waffles OR bacon)`
            let all_plain_text =
                !negated && children.iter().all(|c| matches!(c, AstNode::Text { .. }));
            if all_plain_text {
                let mut group = Vec::new();
                for child in children {
                    if let AstNode::Text { raw, .. } = child {
                        let cleaned = unquote(raw).trim();
                        if !cleaned.is_empty() {
                            let bare = parse_prefix_wildcard(cleaned).unwrap_or(cleaned);
                            free_tokens.push(bare.to_owned());
                            push_unique(&mut group, cleaned);
                        }
                    }
                }
                if group.len() > 1 {
                    out.text_or_groups.push(group);
                }
                return None;
            }

            let mut filter_children = Vec::new();
            for child in children {
                if let Some(f) = extract_ast(child, negated, out, free_tokens) {
                    filter_children.push(f);
                }
            }
            combine_exprs(filter_children, negated)
        }
    }
}

fn parse_prefix_wildcard(raw: &str) -> Option<&str> {
    let prefix = raw.strip_suffix('*')?;
    if prefix.len() >= 2
        && !prefix.contains('*')
        && prefix
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
    {
        Some(prefix)
    } else {
        None
    }
}

fn combine_exprs(mut items: Vec<FilterExpr>, as_and: bool) -> Option<FilterExpr> {
    if items.is_empty() {
        None
    } else if items.len() == 1 {
        Some(items.pop().unwrap())
    } else if as_and {
        Some(FilterExpr::And(items))
    } else {
        Some(FilterExpr::Or(items))
    }
}

fn record_flat_summary(expr: &FilterExpr, negated: bool, out: &mut ParsedQuery) {
    match expr {
        FilterExpr::And(items) | FilterExpr::Or(items) => {
            for item in items {
                record_flat_summary(item, negated, out);
            }
        }
        FilterExpr::Not(inner) => record_flat_summary(inner, !negated, out),
        FilterExpr::Predicate(pred) => match pred {
            FilterPredicate::From(v) => {
                if negated {
                    push_unique(&mut out.exclude_from, v);
                } else {
                    push_unique(&mut out.from, v);
                }
            }
            FilterPredicate::InChannel(v) => {
                if negated {
                    push_unique(&mut out.exclude_in_channels, v);
                } else {
                    push_unique(&mut out.in_channels, v);
                }
            }
            FilterPredicate::Mentions(v) => {
                if negated {
                    push_unique(&mut out.exclude_mentions, v);
                } else {
                    push_unique(&mut out.mentions, v);
                }
            }
            FilterPredicate::Has(v) => {
                if negated {
                    push_unique(&mut out.exclude_has, v);
                } else {
                    push_unique(&mut out.has, v);
                }
            }
            FilterPredicate::AuthorType(v) => {
                if !negated {
                    push_unique(&mut out.author_types, v);
                }
            }
            FilterPredicate::Pinned(b) => {
                out.pinned = Some(if negated { !*b } else { *b });
            }
            FilterPredicate::InThread(b) => {
                out.in_thread = Some(if negated { !*b } else { *b });
            }
            FilterPredicate::After(dt) => {
                if !negated {
                    out.after = Some(*dt);
                }
            }
            FilterPredicate::Before(dt) => {
                if !negated {
                    out.before = Some(*dt);
                }
            }
        },
    }
}

fn build_did_you_mean(
    raw: &str,
    corrections: &[(usize, usize, String, String)],
) -> Option<DidYouMean> {
    if corrections.is_empty() {
        return None;
    }
    let mut sorted = corrections.to_vec();
    sorted.sort_by_key(|(start, _, _, _)| *start);

    let mut rebuilt = String::with_capacity(raw.len() + 16);
    let mut cursor = 0;
    let mut items = Vec::with_capacity(sorted.len());

    for (start, end, from, to) in sorted {
        if start < cursor || end > raw.len() {
            continue;
        }
        rebuilt.push_str(&raw[cursor..start]);
        rebuilt.push_str(&to);
        cursor = end;
        items.push(QueryCorrection { from, to });
    }
    rebuilt.push_str(&raw[cursor..]);

    if items.is_empty() || rebuilt == raw {
        return None;
    }
    Some(DidYouMean {
        query: rebuilt,
        corrections: items,
    })
}

const CANONICAL_FILTER_KEYS: &[&str] = &[
    "from", "in", "with", "to", "mentions", "has", "type", "is", "pinned", "author", "before",
    "after", "during", "on",
];

fn suggest_filter_key(raw: &str) -> Option<&'static str> {
    let lower = raw.to_ascii_lowercase();
    if lower.len() < 2 || is_url_scheme(&lower) {
        return None;
    }
    // Common alias typos
    if lower == "chanel" || lower == "channle" || lower == "channnel" {
        return Some("in");
    }
    let max_dist = if lower.len() <= 4 { 1 } else { 2 };
    suggest_from_list(&lower, CANONICAL_FILTER_KEYS, max_dist)
}

const CANONICAL_HAS_VALUES: &[&str] = &[
    "image", "video", "audio", "voice", "file", "gif", "link", "embed", "reaction", "emoji", "pin",
];

fn suggest_has_value(raw: &str) -> Option<&'static str> {
    let lower = raw.to_ascii_lowercase();
    if lower.len() < 2 {
        return None;
    }
    let max_dist = if lower.len() <= 4 { 1 } else { 2 };
    suggest_from_list(&lower, CANONICAL_HAS_VALUES, max_dist)
}

fn suggest_from_list(
    raw: &str,
    candidates: &[&'static str],
    max_dist: usize,
) -> Option<&'static str> {
    let lower = raw.to_ascii_lowercase();
    let mut best: Option<(&'static str, usize)> = None;
    for &candidate in candidates {
        let d = damerau_levenshtein(&lower, candidate);
        if d > 0 && d <= max_dist && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((candidate, d));
        }
    }
    best.map(|(c, _)| c)
}

/// Optimal String Alignment (Damerau-Levenshtein) distance where adjacent
/// character transpositions (`form` <-> `from`, `vidoe` <-> `video`) cost 1.
pub(crate) fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let m = a.len();
    let n = b.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(dp[i - 2][j - 2] + 1);
            }
            dp[i][j] = val;
        }
    }
    dp[m][n]
}

fn is_url_scheme(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto" | "ftp"
    )
}

pub(crate) fn normalize_has(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "image" | "images" | "photo" | "photos" | "pic" | "pics" | "picture" | "pictures"
        | "png" | "jpg" | "jpeg" | "webp" => Some("image"),
        "video" | "videos" | "clip" | "clips" | "mp4" | "mov" => Some("video"),
        "audio" | "sound" | "mp3" | "wav" => Some("audio"),
        "voice" | "voicenote" | "voice_note" | "voice-note" | "voicememo" | "voice_memo"
        | "transcript" => Some("voice"),
        "file" | "files" | "attachment" | "attachments" | "document" | "documents" | "doc"
        | "docs" | "pdf" | "pdfs" | "spreadsheet" | "csv" | "zip" | "slides" | "presentation"
        | "code" | "text" => Some("file"),
        "gif" | "gifs" => Some("gif"),
        "link" | "links" | "url" | "urls" => Some("link"),
        "embed" | "embeds" => Some("embed"),
        "reaction" | "reactions" => Some("reaction"),
        "emoji" | "emojis" | "custom-emoji" | "custom_emoji" | "customemoji" => Some("emoji"),
        "pin" | "pinned" => Some("pin"),
        _ => None,
    }
}

pub(crate) fn normalize_author_type(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "user" | "users" | "member" | "human" => Some("user"),
        "guest" | "guests" => Some("guest"),
        "bot" | "bots" | "webhook" | "app" => Some("bot"),
        _ => None,
    }
}

pub(crate) fn parse_date_bound(raw: &str, start_of_period: bool) -> Option<DateTime<Utc>> {
    parse_date_bound_at(raw, start_of_period, Utc::now())
}

pub(crate) fn parse_date_bound_at(
    raw: &str,
    start_of_period: bool,
    now: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let s = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(date) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return date_range_edge(date, date, start_of_period);
    }

    let lower = s.to_ascii_lowercase().replace([' ', '_'], "-");
    let today = now.date_naive();

    // Slack-style relative dates (`today`, `yesterday`, `week`, `last-week`, `month`, `last-month`, `year`, `7d`, `24h`)
    match lower.as_str() {
        "today" => return date_range_edge(today, today, start_of_period),
        "yesterday" => {
            let y = today.pred_opt()?;
            return date_range_edge(y, y, start_of_period);
        }
        "week" | "this-week" => {
            let days_from_mon = today.weekday().num_days_from_monday() as i64;
            let start = today - Duration::days(days_from_mon);
            let end = start + Duration::days(6);
            return date_range_edge(start, end, start_of_period);
        }
        "last-week" => {
            let days_from_mon = today.weekday().num_days_from_monday() as i64;
            let start = today - Duration::days(days_from_mon + 7);
            let end = start + Duration::days(6);
            return date_range_edge(start, end, start_of_period);
        }
        "month" | "this-month" => {
            return month_range_edge(today.year(), today.month(), start_of_period);
        }
        "last-month" => {
            let (y, m) = if today.month() == 1 {
                (today.year() - 1, 12)
            } else {
                (today.year(), today.month() - 1)
            };
            return month_range_edge(y, m, start_of_period);
        }
        "year" | "this-year" => return year_range_edge(today.year(), start_of_period),
        "last-year" => return year_range_edge(today.year() - 1, start_of_period),
        _ => {}
    }

    // Relative duration shorthands: `7d`, `30d`, `24h`
    if let Some(days_str) = lower.strip_suffix('d')
        && let Ok(days) = days_str.parse::<i64>()
        && (1..=3650).contains(&days)
    {
        return Some(now - Duration::days(days));
    }
    if let Some(hours_str) = lower.strip_suffix('h')
        && let Ok(hours) = hours_str.parse::<i64>()
        && (1..=8760).contains(&hours)
    {
        return Some(now - Duration::hours(hours));
    }

    // Bare 4-digit year: `during:2026`, `after:2025`
    if lower.len() == 4
        && let Ok(year) = lower.parse::<i32>()
        && (1970..=2100).contains(&year)
    {
        return year_range_edge(year, start_of_period);
    }

    // Named month (`during:january`, `before:dec`) or `jan-2026` / `january-2026`
    if let Some(month) = parse_month_name(&lower) {
        let year = if month <= today.month() {
            today.year()
        } else {
            today.year() - 1
        };
        return month_range_edge(year, month, start_of_period);
    }
    if let Some((a, b)) = lower.split_once('-') {
        if let (Some(month), Ok(year)) = (parse_month_name(a), b.parse::<i32>())
            && (1970..=2100).contains(&year)
        {
            return month_range_edge(year, month, start_of_period);
        }
        if let (Ok(year), Ok(month)) = (a.parse::<i32>(), b.parse::<u32>())
            && (1..=12).contains(&month)
        {
            return month_range_edge(year, month, start_of_period);
        }
    }
    None
}

fn date_range_edge(
    start: NaiveDate,
    end: NaiveDate,
    start_of_period: bool,
) -> Option<DateTime<Utc>> {
    let naive = if start_of_period {
        start.and_hms_opt(0, 0, 0)?
    } else {
        end.and_hms_milli_opt(23, 59, 59, 999)?
    };
    Some(Utc.from_utc_datetime(&naive))
}

fn month_range_edge(year: i32, month: u32, start_of_period: bool) -> Option<DateTime<Utc>> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    if start_of_period {
        return date_range_edge(first, first, true);
    }
    let next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)?
    };
    let last = next_month.pred_opt()?;
    date_range_edge(first, last, false)
}

fn year_range_edge(year: i32, start_of_period: bool) -> Option<DateTime<Utc>> {
    let first = NaiveDate::from_ymd_opt(year, 1, 1)?;
    let last = NaiveDate::from_ymd_opt(year, 12, 31)?;
    date_range_edge(first, last, start_of_period)
}

fn parse_month_name(s: &str) -> Option<u32> {
    match s {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn parse_during(raw: &str) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let start = parse_date_bound(raw, true)?;
    let end = parse_date_bound(raw, false)?;
    Some((start, end))
}

pub(crate) fn push_unique(list: &mut Vec<String>, value: &str) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return;
    }
    if !list
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(trimmed))
    {
        list.push(trimmed.to_owned());
    }
}

fn split_filter_token(token: &str) -> Option<(&str, &str)> {
    if token.starts_with('"') {
        return None;
    }
    let idx = token.find(':')?;
    let (key, rest) = token.split_at(idx);
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    if is_url_scheme(key) || key.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((key, &rest[1..]))
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_discord_and_slack_inline_filters_and_preserves_urls_and_phrases() {
        let parsed = parse_inline(
            r#"from:@joswayski from:"Jose Valerio" in:#general mentions:@alice has:image has:voice is:pinned before:2026-12-15 after:2026-11-01 "red car" https://caper.chat"#,
        );
        assert_eq!(parsed.from, vec!["joswayski", "Jose Valerio"]);
        assert_eq!(parsed.in_channels, vec!["general"]);
        assert_eq!(parsed.mentions, vec!["alice"]);
        assert_eq!(parsed.has, vec!["image", "voice"]);
        assert_eq!(parsed.pinned, Some(true));
        assert!(parsed.after.is_some());
        assert!(parsed.before.is_some());
        assert_eq!(parsed.text, r#""red car" https://caper.chat"#);
        assert!(parsed.did_you_mean.is_none());
    }

    #[test]
    fn parses_during_month_range() {
        let parsed = parse_inline("during:2026-12 invoice");
        assert_eq!(parsed.text, "invoice");
        assert_eq!(
            parsed.after.unwrap().to_rfc3339(),
            "2026-12-01T00:00:00+00:00"
        );
        assert_eq!(
            parsed.before.unwrap().format("%Y-%m-%d").to_string(),
            "2026-12-31"
        );
    }

    #[test]
    fn parses_emoji_filter_and_dm_in_selectors() {
        let parsed = parse_inline(r#"in:dms in:@alice has:emoji has:reaction "screaming""#);
        assert_eq!(parsed.in_channels, vec!["dms", "@alice"]);
        assert_eq!(parsed.has, vec!["emoji", "reaction"]);
        assert_eq!(parsed.text, r#""screaming""#);
    }

    #[test]
    fn parses_caperql_grouped_values_and_boolean_ast() {
        let parsed = parse_inline(r#"from:(ron OR leslie) has:(image OR video) waffles"#);
        assert_eq!(parsed.from, vec!["ron", "leslie"]);
        assert_eq!(parsed.has, vec!["image", "video"]);
        assert_eq!(parsed.text, "waffles");
        assert_eq!(
            parsed.filter_expr,
            Some(FilterExpr::And(vec![
                FilterExpr::Or(vec![
                    FilterExpr::Predicate(FilterPredicate::From("ron".into())),
                    FilterExpr::Predicate(FilterPredicate::From("leslie".into())),
                ]),
                FilterExpr::Or(vec![
                    FilterExpr::Predicate(FilterPredicate::Has("image".into())),
                    FilterExpr::Predicate(FilterPredicate::Has("video".into())),
                ]),
            ]))
        );
    }

    #[test]
    fn parses_caperql_negation_and_text_or_groups() {
        let parsed = parse_inline(r#"-from:jerry NOT has:emoji (waffles OR bacon) -calzones"#);
        assert_eq!(parsed.exclude_from, vec!["jerry"]);
        assert_eq!(parsed.exclude_has, vec!["emoji"]);
        assert_eq!(parsed.exclude_terms, vec!["calzones"]);
        assert_eq!(parsed.text_or_groups, vec![vec!["waffles", "bacon"]]);
        assert_eq!(parsed.text, "waffles bacon");
    }

    #[test]
    fn parses_nested_parenthesized_boolean_filters() {
        let parsed = parse_inline(r#"(from:ron has:voice) OR (from:leslie has:file)"#);
        assert_eq!(parsed.from, vec!["ron", "leslie"]);
        assert_eq!(parsed.has, vec!["voice", "file"]);
        assert_eq!(
            parsed.filter_expr,
            Some(FilterExpr::Or(vec![
                FilterExpr::And(vec![
                    FilterExpr::Predicate(FilterPredicate::From("ron".into())),
                    FilterExpr::Predicate(FilterPredicate::Has("voice".into())),
                ]),
                FilterExpr::And(vec![
                    FilterExpr::Predicate(FilterPredicate::From("leslie".into())),
                    FilterExpr::Predicate(FilterPredicate::Has("file".into())),
                ]),
            ]))
        );
    }

    #[test]
    fn suggests_did_you_mean_for_filter_key_and_value_typos() {
        let parsed = parse_inline("form:ron has:vidoe waffles");
        let dym = parsed.did_you_mean.expect("expected typo suggestion");
        assert_eq!(dym.query, "from:ron has:video waffles");
        assert_eq!(
            dym.corrections,
            vec![
                QueryCorrection {
                    from: "form:ron".into(),
                    to: "from:ron".into()
                },
                QueryCorrection {
                    from: "has:vidoe".into(),
                    to: "has:video".into()
                },
            ]
        );
    }

    #[test]
    fn ignores_timestamps_and_urls_for_typo_suggestions() {
        let parsed = parse_inline("meet at 10:30 https://caper.chat");
        assert!(parsed.did_you_mean.is_none());
        assert_eq!(parsed.text, "meet at 10:30 https://caper.chat");
    }

    #[test]
    fn parses_slack_quotes_explicit_and_wildcards_self_dm_and_type() {
        let parsed = parse_inline(
            r#"from:me with:@sarah to:me type:pdf "quarterly budget" waffles AND bacon chees*"#,
        );
        assert_eq!(parsed.from, vec!["me"]);
        assert_eq!(parsed.in_channels, vec!["@sarah"]);
        assert_eq!(parsed.mentions, vec!["me"]);
        assert_eq!(parsed.has, vec!["file"]);
        assert_eq!(parsed.exact_phrases, vec!["quarterly budget"]);
        assert_eq!(parsed.required_terms, vec!["waffles", "bacon"]);
        assert_eq!(parsed.prefix_terms, vec!["chees"]);
    }

    #[test]
    fn parses_slack_natural_and_relative_dates() {
        let now = Utc.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        assert_eq!(
            parse_date_bound_at("today", true, now)
                .unwrap()
                .format("%Y-%m-%d")
                .to_string(),
            "2026-12-18"
        );
        assert_eq!(
            parse_date_bound_at("yesterday", true, now)
                .unwrap()
                .format("%Y-%m-%d")
                .to_string(),
            "2026-12-17"
        );
        assert_eq!(
            parse_date_bound_at("january", true, now)
                .unwrap()
                .format("%Y-%m-%d")
                .to_string(),
            "2026-01-01"
        );
        assert_eq!(
            parse_date_bound_at("2025", false, now)
                .unwrap()
                .format("%Y-%m-%d")
                .to_string(),
            "2025-12-31"
        );
        assert_eq!(
            parse_date_bound_at("last-month", true, now)
                .unwrap()
                .format("%Y-%m-%d")
                .to_string(),
            "2026-11-01"
        );
        assert_eq!(
            parse_date_bound_at("7d", true, now)
                .unwrap()
                .format("%Y-%m-%d")
                .to_string(),
            "2026-12-11"
        );
    }
}
