//! Condition parser and evaluator for keyboard bindings of spec 15 B152 and A42.

pub const CONDITION_MAX_BRACKET_DEPTH: usize = 64;
pub const CONDITION_MAX_NOT_RUN: usize = 64;

const KEYWORD_AND: &str = "and";
const KEYWORD_OR: &str = "or";
const KEYWORD_NOT: &str = "not";
const OPEN_BRACKET: char = '(';
const CLOSE_BRACKET: char = ')';
const NAME_EXTRA_START: char = '_';

const NAME_TERMINAL_FOCUSED: &str = "terminal_focused";
const NAME_TERMINAL_NOT_FOCUSED: &str = "terminal_not_focused";
const NAME_PREVIEW_FOCUSED: &str = "preview_focused";
const NAME_PREVIEW_NOT_FOCUSED: &str = "preview_not_focused";
const NAME_EDITABLE_FIELD_FOCUSED: &str = "editable_field_focused";
const NAME_EMPTY_COMPOSER_FOCUSED: &str = "empty_composer_focused";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BindingConditionContext {
    pub terminal_focused: bool,
    pub preview_focused: bool,
    pub editable_field_focused: bool,
    pub empty_composer_focused: bool,
}

impl BindingConditionContext {
    pub fn name_is_true(&self, name: &str) -> bool {
        match name {
            NAME_TERMINAL_FOCUSED => self.terminal_focused,
            NAME_TERMINAL_NOT_FOCUSED => !self.terminal_focused,
            NAME_PREVIEW_FOCUSED => self.preview_focused,
            NAME_PREVIEW_NOT_FOCUSED => !self.preview_focused,
            NAME_EDITABLE_FIELD_FOCUSED => self.editable_field_focused,
            NAME_EMPTY_COMPOSER_FOCUSED => self.empty_composer_focused,
            _ => false,
        }
    }

    pub fn evaluate_optional(&self, condition: Option<&str>) -> bool {
        match condition {
            None => true,
            Some(text) => evaluate_condition(text, |name| self.name_is_true(name)).unwrap_or(false),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Condition {
    Name(String),
    Not(Box<Condition>),
    And(Vec<Condition>),
    Or(Vec<Condition>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Name(String),
    And,
    Or,
    Not,
    Open,
    Close,
}

pub fn condition_is_readable(text: &str) -> bool {
    parse_condition(text).is_some()
}

/// Evaluate a readable condition using a truth lookup for each name.
/// Returns None when the condition cannot be read.
pub fn evaluate_condition(text: &str, name_is_true: impl Fn(&str) -> bool) -> Option<bool> {
    let condition = parse_condition(text)?;
    Some(condition_holds(&condition, &name_is_true))
}

pub fn conditions_equal(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => match (parse_condition(left), parse_condition(right)) {
            (Some(left), Some(right)) => left == right,
            _ => false,
        },
        _ => false,
    }
}

fn parse_condition(text: &str) -> Option<Condition> {
    let tokens = tokenize(text)?;
    if tokens.is_empty() {
        return None;
    }
    let mut parser = Parser {
        tokens,
        position: 0,
        bracket_depth: 0,
    };
    let condition = parser.parse_or()?;
    if parser.peek().is_some() {
        return None;
    }
    Some(condition)
}

fn condition_holds<F: Fn(&str) -> bool>(condition: &Condition, name_is_true: &F) -> bool {
    match condition {
        Condition::Name(name) => name_is_true(name.as_str()),
        Condition::Not(inner) => !condition_holds(inner, name_is_true),
        Condition::And(items) => items.iter().all(|item| condition_holds(item, name_is_true)),
        Condition::Or(items) => items.iter().any(|item| condition_holds(item, name_is_true)),
    }
}

fn tokenize(text: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == OPEN_BRACKET {
            chars.next();
            tokens.push(Token::Open);
            continue;
        }
        if ch == CLOSE_BRACKET {
            chars.next();
            tokens.push(Token::Close);
            continue;
        }
        if !is_name_start(ch) {
            return None;
        }
        let mut word = String::new();
        while let Some(&next) = chars.peek() {
            if is_name_continue(next) {
                word.push(next);
                chars.next();
            } else {
                break;
            }
        }
        push_word_tokens(&word, &mut tokens)?;
    }
    Some(tokens)
}

fn push_word_tokens(word: &str, tokens: &mut Vec<Token>) -> Option<()> {
    if word == KEYWORD_AND {
        tokens.push(Token::And);
        return Some(());
    }
    if word == KEYWORD_OR {
        tokens.push(Token::Or);
        return Some(());
    }
    if word == KEYWORD_NOT {
        tokens.push(Token::Not);
        return Some(());
    }
    let mut repeated_not = 0usize;
    // Joined words such as notnot count as multiple not tokens for parity with core rules.
    for chunk in word.as_bytes().chunks(KEYWORD_NOT.len()) {
        if chunk != KEYWORD_NOT.as_bytes() {
            repeated_not = 0;
            break;
        }
        repeated_not = repeated_not.checked_add(1)?;
    }
    if repeated_not > 0 {
        for _ in 0..repeated_not {
            tokens.push(Token::Not);
        }
        return Some(());
    }
    tokens.push(Token::Name(word.to_string()));
    Some(())
}

fn is_name_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == NAME_EXTRA_START
}

fn is_name_continue(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == NAME_EXTRA_START
}

struct Parser {
    tokens: Vec<Token>,
    position: usize,
    bracket_depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.position)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.position).cloned()?;
        self.position = self.position.saturating_add(1);
        Some(token)
    }

    fn parse_or(&mut self) -> Option<Condition> {
        let first = self.parse_and()?;
        if !matches!(self.peek(), Some(&Token::Or)) {
            return Some(first);
        }
        let mut items = Vec::new();
        push_or_operand(&mut items, first);
        while matches!(self.peek(), Some(&Token::Or)) {
            self.next()?;
            let operand = self.parse_and()?;
            push_or_operand(&mut items, operand);
        }
        Some(Condition::Or(items))
    }

    fn parse_and(&mut self) -> Option<Condition> {
        let first = self.parse_unary()?;
        if !matches!(self.peek(), Some(&Token::And)) {
            return Some(first);
        }
        let mut items = Vec::new();
        push_and_operand(&mut items, first);
        while matches!(self.peek(), Some(&Token::And)) {
            self.next()?;
            let operand = self.parse_unary()?;
            push_and_operand(&mut items, operand);
        }
        Some(Condition::And(items))
    }

    fn parse_unary(&mut self) -> Option<Condition> {
        let mut not_count = 0usize;
        while matches!(self.peek(), Some(&Token::Not)) {
            self.next()?;
            not_count = not_count.checked_add(1)?;
            if not_count > CONDITION_MAX_NOT_RUN {
                return None;
            }
        }
        let mut condition = self.parse_primary()?;
        for _ in 0..not_count {
            condition = Condition::Not(Box::new(condition));
        }
        Some(condition)
    }

    fn parse_primary(&mut self) -> Option<Condition> {
        match self.next()? {
            Token::Name(name) => Some(Condition::Name(name)),
            Token::Open => self.parse_bracketed(),
            _ => None,
        }
    }

    fn parse_bracketed(&mut self) -> Option<Condition> {
        if self.bracket_depth >= CONDITION_MAX_BRACKET_DEPTH {
            return None;
        }
        self.bracket_depth = self.bracket_depth.checked_add(1)?;
        let inner = self.parse_or()?;
        match self.next()? {
            Token::Close => {
                self.bracket_depth = self.bracket_depth.checked_sub(1)?;
                Some(inner)
            }
            _ => None,
        }
    }
}

fn push_and_operand(items: &mut Vec<Condition>, condition: Condition) {
    match condition {
        Condition::And(inner) => items.extend(inner),
        other => items.push(other),
    }
}

fn push_or_operand(items: &mut Vec<Condition>, condition: Condition) {
    match condition {
        Condition::Or(inner) => items.extend(inner),
        other => items.push(other),
    }
}
