//! Turning the text of a formula into a tree.

use crate::load::reader::valid_name;

/// The most levels a formula may have. A level is a bracket or an operator
/// inside another, and a chain such as `1 + 1 + 1` adds one for each `+`. This
/// keeps every later pass, which recurses over the tree, within the stack.
pub(super) const MAX_DEPTH: u32 = 200;

/// A parsed formula.
#[derive(Debug, PartialEq)]
pub(super) enum Expr {
    Number(f64),
    Boolean(bool),
    Text(String),
    Name(String),
    /// `value.name`
    Attr(Box<Expr>, String),
    /// `value[key]`
    Index(Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Not(Box<Expr>),
    Negate(Box<Expr>),
    Binary(Op, Box<Expr>, Box<Expr>),
}

/// The operators that take two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Op {
    Or,
    And,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Add,
    Subtract,
    Multiply,
    Divide,
}

/// How tightly operators bind, loosest first.
const OR: u8 = 1;
const AND: u8 = 2;
const NOT: u8 = 3;
const COMPARISON: u8 = 4;
const SUM: u8 = 5;
const PRODUCT: u8 = 6;
const NEGATE: u8 = 7;

impl Op {
    pub fn symbol(self) -> &'static str {
        match self {
            Op::Or => "or",
            Op::And => "and",
            Op::Equal => "==",
            Op::NotEqual => "!=",
            Op::Less => "<",
            Op::LessEqual => "<=",
            Op::Greater => ">",
            Op::GreaterEqual => ">=",
            Op::Add => "+",
            Op::Subtract => "-",
            Op::Multiply => "*",
            Op::Divide => "/",
        }
    }

    fn level(self) -> u8 {
        match self {
            Op::Or => OR,
            Op::And => AND,
            Op::Equal
            | Op::NotEqual
            | Op::Less
            | Op::LessEqual
            | Op::Greater
            | Op::GreaterEqual => COMPARISON,
            Op::Add | Op::Subtract => SUM,
            Op::Multiply | Op::Divide => PRODUCT,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    /// A name or a word such as `and`.
    Word(String),
    Symbol(&'static str),
    End,
}

impl Token {
    /// The token as it appears in an error message.
    fn shown(&self) -> String {
        match self {
            Token::Number(n) => format!("'{n}'"),
            Token::Text(_) => "a text".to_string(),
            Token::Word(word) => format!("'{word}'"),
            Token::Symbol(symbol) => format!("'{symbol}'"),
            Token::End => "the end".to_string(),
        }
    }

    fn operator(&self) -> Option<Op> {
        let op = match self {
            Token::Word(word) => match word.as_str() {
                "or" => Op::Or,
                "and" => Op::And,
                _ => return None,
            },
            Token::Symbol(symbol) => match *symbol {
                "==" => Op::Equal,
                "!=" => Op::NotEqual,
                "<" => Op::Less,
                "<=" => Op::LessEqual,
                ">" => Op::Greater,
                ">=" => Op::GreaterEqual,
                "+" => Op::Add,
                "-" => Op::Subtract,
                "*" => Op::Multiply,
                "/" => Op::Divide,
                _ => return None,
            },
            _ => return None,
        };
        Some(op)
    }
}

/// A token and the character it starts at, counted from 1.
type Spanned = (Token, usize);

fn at(position: usize, message: impl std::fmt::Display) -> String {
    format!("at character {position}: {message}")
}

fn tokens(source: &str) -> Result<Vec<Spanned>, String> {
    let chars: Vec<char> = source.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_';
    // The first index from `start` whose character does not satisfy `test`.
    let end_of = |start: usize, test: &dyn Fn(char) -> bool| {
        (start..chars.len())
            .find(|&i| !test(chars[i]))
            .unwrap_or(chars.len())
    };
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let position = i + 1;
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let token = if c.is_ascii_digit() {
            let digit = |c: char| c.is_ascii_digit();
            let mut end = end_of(i, &digit);
            if chars.get(end) == Some(&'.') {
                if !chars.get(end + 1).is_some_and(|&c| digit(c)) {
                    return Err(at(end + 1, "a number needs digits after its '.'"));
                }
                end = end_of(end + 1, &digit);
            }
            if chars.get(end).is_some_and(|&c| word(c)) {
                let message = "a number is digits with an optional decimal part, \
                               with no exponent or other letters";
                return Err(at(end + 1, message));
            }
            let text: String = chars[i..end].iter().collect();
            i = end;
            match text.parse::<f64>() {
                Ok(n) if n.is_finite() => Token::Number(n),
                _ => return Err(at(position, "this number is too large")),
            }
        } else if word(c) {
            let end = end_of(i, &word);
            let text: String = chars[i..end].iter().collect();
            i = end;
            if !valid_name(&text) {
                let message = format!(
                    "'{text}' is not a valid name: use lowercase letters, digits and '_', \
                     starting with a letter"
                );
                return Err(at(position, message));
            }
            Token::Word(text)
        } else if c == '\'' {
            let end = end_of(i + 1, &|c| c != '\'');
            if end == chars.len() {
                return Err(at(position, "this quote is never closed"));
            }
            let text = chars[i + 1..end].iter().collect();
            i = end + 1;
            Token::Text(text)
        } else {
            let pair = match (c, next) {
                ('=', Some('=')) => Some("=="),
                ('!', Some('=')) => Some("!="),
                ('<', Some('=')) => Some("<="),
                ('>', Some('=')) => Some(">="),
                _ => None,
            };
            if let Some(symbol) = pair {
                i += 2;
                Token::Symbol(symbol)
            } else {
                let symbol = match c {
                    '+' => "+",
                    '-' => "-",
                    '*' => "*",
                    '/' => "/",
                    '<' => "<",
                    '>' => ">",
                    '(' => "(",
                    ')' => ")",
                    '[' => "[",
                    ']' => "]",
                    ',' => ",",
                    '.' => ".",
                    '=' => return Err(at(position, "use '==' to compare")),
                    '!' => return Err(at(position, "use 'not' rather than '!'")),
                    '&' => return Err(at(position, "use 'and' rather than '&&'")),
                    '|' => return Err(at(position, "use 'or' rather than '||'")),
                    '"' => return Err(at(position, "use single quotes for text, as in 'crit'")),
                    other => {
                        let message = format!("'{}' has no meaning here", other.escape_debug());
                        return Err(at(position, message));
                    }
                };
                i += 1;
                Token::Symbol(symbol)
            }
        };
        tokens.push((token, position));
    }
    tokens.push((Token::End, chars.len() + 1));
    Ok(tokens)
}

/// A tree and the number of levels it has.
type Tree = (Expr, u32);

struct Parser {
    tokens: Vec<Spanned>,
    next: usize,
    /// How many calls of [`Parser::expression`] are running.
    nesting: u32,
}

fn too_deep() -> String {
    format!("the formula is too long or too deeply nested: the limit is {MAX_DEPTH} levels")
}

/// One level more than the deepest part.
fn above(deepest: u32) -> Result<u32, String> {
    if deepest >= MAX_DEPTH {
        Err(too_deep())
    } else {
        Ok(deepest + 1)
    }
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.next].0
    }

    fn position(&self) -> usize {
        self.tokens[self.next].1
    }

    fn advance(&mut self) -> Token {
        let token = self.tokens[self.next].0.clone();
        // The final `End` is never passed.
        if self.next + 1 < self.tokens.len() {
            self.next += 1;
        }
        token
    }

    fn eat(&mut self, symbol: &str) -> bool {
        let found = matches!(self.peek(), Token::Symbol(s) if *s == symbol);
        if found {
            self.advance();
        }
        found
    }

    /// Reads operators that bind at least as tightly as `level`.
    fn expression(&mut self, level: u8) -> Result<Tree, String> {
        if self.nesting >= MAX_DEPTH {
            return Err(too_deep());
        }
        self.nesting += 1;
        let mut left = self.prefix(level)?;
        while let Some(op) = self.peek().operator() {
            if op.level() < level {
                break;
            }
            self.advance();
            // Operators of one level group from the left, so the right side
            // takes only tighter ones.
            let right = self.expression(op.level() + 1)?;
            left = binary(op, left, right)?;
            if op.level() == COMPARISON {
                self.no_chain()?;
            }
        }
        self.nesting -= 1;
        Ok(left)
    }

    /// Rejects a second comparison straight after one.
    fn no_chain(&self) -> Result<(), String> {
        if self.peek().operator().map(Op::level) != Some(COMPARISON) {
            return Ok(());
        }
        let message = "comparisons do not chain: write '1 < x and x < 5' \
                       rather than '1 < x < 5'";
        Err(at(self.position(), message))
    }

    fn prefix(&mut self, level: u8) -> Result<Tree, String> {
        if matches!(self.peek(), Token::Word(word) if word == "not") {
            if level > NOT {
                return Err(at(self.position(), "put brackets around 'not ...' here"));
            }
            self.advance();
            let (operand, depth) = self.expression(NOT)?;
            Ok((Expr::Not(Box::new(operand)), above(depth)?))
        } else if self.eat("-") {
            let (operand, depth) = self.expression(NEGATE)?;
            Ok((Expr::Negate(Box::new(operand)), above(depth)?))
        } else {
            self.postfix()
        }
    }

    /// A value followed by any number of `.name` and `[key]`.
    fn postfix(&mut self) -> Result<Tree, String> {
        let value = self.primary()?;
        if matches!(self.peek(), Token::Symbol("." | "[" | "(")) {
            self.suffixes(value)
        } else {
            Ok(value)
        }
    }

    fn suffixes(&mut self, (mut value, mut depth): Tree) -> Result<Tree, String> {
        loop {
            let position = self.position();
            if self.eat(".") {
                value = Expr::Attr(Box::new(value), self.attribute()?);
                depth = above(depth)?;
            } else if self.eat("[") {
                let (key, key_depth) = self.expression(OR)?;
                self.close("]", "[", position)?;
                value = Expr::Index(Box::new(value), Box::new(key));
                depth = above(depth.max(key_depth))?;
            } else if matches!(self.peek(), Token::Symbol("(")) {
                return Err(at(position, "only a function name can be followed by '('"));
            } else {
                return Ok((value, depth));
            }
        }
    }

    /// The name after a `.`.
    fn attribute(&mut self) -> Result<String, String> {
        let position = self.position();
        match self.advance() {
            Token::Word(name) => Ok(name),
            _ => Err(at(position, "expected a name after '.'")),
        }
    }

    // A debug build gives every temporary its own place on the stack, so the
    // functions that recurse hand the rest to ones that do not.
    fn primary(&mut self) -> Result<Tree, String> {
        let position = self.position();
        if self.eat("(") {
            let inner = self.expression(OR)?;
            self.close(")", "(", position)?;
            return Ok(inner);
        }
        match self.atom()? {
            Expr::Name(name) if matches!(self.peek(), Token::Symbol("(")) => {
                let open = self.position();
                self.advance();
                self.call(name, open)
            }
            atom => Ok((atom, 1)),
        }
    }

    /// A number, text, boolean or name.
    fn atom(&mut self) -> Result<Expr, String> {
        let position = self.position();
        let value = match self.advance() {
            Token::Number(n) => Expr::Number(n),
            Token::Text(text) => Expr::Text(text),
            Token::Word(word) => match word.as_str() {
                "true" => Expr::Boolean(true),
                "false" => Expr::Boolean(false),
                "and" | "or" | "not" => {
                    return Err(at(position, format!("expected a value, found '{word}'")));
                }
                _ => Expr::Name(word),
            },
            Token::End => {
                return Err(at(position, "the formula ends where a value is expected"));
            }
            token => {
                let message = format!("expected a value, found {}", token.shown());
                return Err(at(position, message));
            }
        };
        Ok(value)
    }

    /// The arguments of a call, after its `(`.
    fn call(&mut self, name: String, open: usize) -> Result<Tree, String> {
        let mut arguments = Vec::new();
        let mut deepest = 0;
        if !self.eat(")") {
            loop {
                let (argument, depth) = self.expression(OR)?;
                arguments.push(argument);
                deepest = deepest.max(depth);
                if !self.eat(",") {
                    break;
                }
            }
            self.close(")", "(", open)?;
        }
        Ok((Expr::Call(name, arguments), above(deepest)?))
    }

    fn close(&mut self, closer: &str, opener: &str, opened: usize) -> Result<(), String> {
        if self.eat(closer) {
            Ok(())
        } else if *self.peek() == Token::End {
            Err(at(opened, format!("this '{opener}' is never closed")))
        } else {
            let message = format!("expected '{closer}', found {}", self.peek().shown());
            Err(at(self.position(), message))
        }
    }
}

fn binary(op: Op, left: Tree, right: Tree) -> Result<Tree, String> {
    let depth = above(left.1.max(right.1))?;
    Ok((Expr::Binary(op, Box::new(left.0), Box::new(right.0)), depth))
}

/// Parses a whole formula. The error is a message for the user.
pub(super) fn parse(source: &str) -> Result<Expr, String> {
    let mut parser = Parser {
        tokens: tokens(source)?,
        next: 0,
        nesting: 0,
    };
    if *parser.peek() == Token::End {
        return Err("the formula is empty".to_string());
    }
    let (expression, _) = parser.expression(OR)?;
    let position = parser.position();
    match parser.peek() {
        Token::End => Ok(expression),
        Token::Symbol(")") => Err(at(position, "this ')' has no matching '('")),
        Token::Symbol("]") => Err(at(position, "this ']' has no matching '['")),
        token => {
            let message = format!("expected an operator or the end, found {}", token.shown());
            Err(at(position, message))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree with every group in brackets.
    fn shown(expression: &Expr) -> String {
        match expression {
            Expr::Number(n) => n.to_string(),
            Expr::Boolean(b) => b.to_string(),
            Expr::Text(text) => format!("'{text}'"),
            Expr::Name(name) => name.clone(),
            Expr::Attr(value, name) => format!("{}.{name}", shown(value)),
            Expr::Index(value, key) => format!("{}[{}]", shown(value), shown(key)),
            Expr::Call(name, arguments) => {
                let arguments: Vec<String> = arguments.iter().map(shown).collect();
                format!("{name}({})", arguments.join(", "))
            }
            Expr::Not(value) => format!("(not {})", shown(value)),
            Expr::Negate(value) => format!("(-{})", shown(value)),
            Expr::Binary(op, left, right) => {
                format!("({} {} {})", shown(left), op.symbol(), shown(right))
            }
        }
    }

    #[test]
    fn precedence() {
        for (source, expected) in [
            ("1 + 2 * 3", "(1 + (2 * 3))"),
            ("1 * 2 + 3", "((1 * 2) + 3)"),
            ("8 - 4 - 2", "((8 - 4) - 2)"),
            ("8 / 4 / 2", "((8 / 4) / 2)"),
            ("-2 * 3", "((-2) * 3)"),
            ("- - 2", "(-(-2))"),
            ("2 - -1", "(2 - (-1))"),
            ("-item.cost", "(-item.cost)"),
            ("-t[1]", "(-t[1])"),
            ("a or b and c", "(a or (b and c))"),
            ("a and b or c", "((a and b) or c)"),
            ("not a == b", "(not (a == b))"),
            ("not a and b", "((not a) and b)"),
            ("a and not b or c", "((a and (not b)) or c)"),
            ("not not a", "(not (not a))"),
            ("a + 1 < b * 2", "((a + 1) < (b * 2))"),
            ("a < b == false", ""),
            ("(a < b) == false", "((a < b) == false)"),
            ("(1 + 2) * 3", "((1 + 2) * 3)"),
            ("min(1, max(2, 3)) + f()", "(min(1, max(2, 3)) + f())"),
            ("t[floor + 1] * floor(2.5)", "(t[(floor + 1)] * floor(2.5))"),
            ("item.and == 'a b'", "(item.and == 'a b')"),
            ("\n 1\t+\r\n2 ", "(1 + 2)"),
        ] {
            match parse(source) {
                Ok(tree) => assert_eq!(shown(&tree), expected, "{source}"),
                Err(error) => assert!(expected.is_empty(), "{source}: {error}"),
            }
        }
    }

    #[test]
    fn errors_say_what_and_where() {
        for (source, expected) in [
            ("", "the formula is empty"),
            ("   ", "the formula is empty"),
            ("a = 1", "at character 3: use '==' to compare"),
            ("a && b", "at character 3: use 'and'"),
            ("a || b", "at character 3: use 'or'"),
            ("!a", "at character 1: use 'not'"),
            ("a == \"x\"", "at character 6: use single quotes"),
            ("a == 'x", "at character 6: this quote is never closed"),
            ("(1 + 2", "at character 1: this '(' is never closed"),
            ("min(1, 2", "at character 4: this '(' is never closed"),
            ("t[1", "at character 2: this '[' is never closed"),
            ("(1 2)", "at character 4: expected ')', found '2'"),
            ("1 + 2)", "at character 6: this ')' has no matching '('"),
            ("1]", "at character 2: this ']' has no matching '['"),
            ("1 2", "at character 3: expected an operator or the end"),
            ("1 +", "at character 4: the formula ends where a value"),
            ("+ 1", "at character 1: expected a value, found '+'"),
            ("a and or b", "at character 7: expected a value, found 'or'"),
            ("1 < x < 5", "at character 7: comparisons do not chain"),
            ("a == b != c", "at character 8: comparisons do not chain"),
            ("a == not b", "at character 6: put brackets around 'not"),
            ("-not a", "at character 2: put brackets around 'not"),
            ("1.", "at character 2: a number needs digits"),
            (".5", "at character 1: expected a value, found '.'"),
            ("1e5", "at character 2: a number is digits"),
            ("2x", "at character 2: a number is digits"),
            ("Gold + 1", "at character 1: 'Gold' is not a valid name"),
            ("_a", "at character 1: '_a' is not a valid name"),
            ("item.1", "at character 6: expected a name after '.'"),
            ("(f)(1)", "at character 4: only a function name"),
            ("a # b", "at character 3: '#' has no meaning here"),
            // Positions count characters, not bytes.
            ("'é€' + é", "at character 8: 'é' is not a valid name"),
            ("'é€' $", "at character 6: '$' has no meaning here"),
        ] {
            let error = parse(source).expect_err(source);
            assert!(error.starts_with(expected), "{source}: {error}");
        }
        let huge = "9".repeat(400);
        assert!(parse(&huge).unwrap_err().contains("too large"));
    }

    #[test]
    fn depth_is_limited() {
        let n = MAX_DEPTH as usize;
        // Exactly at the limit, then one over.
        for (ok, over) in [
            (vec!["1"; n].join("+"), vec!["1"; n + 1].join("+")),
            (
                format!("{}1{}", "(".repeat(n - 1), ")".repeat(n - 1)),
                format!("{}1{}", "(".repeat(n), ")".repeat(n)),
            ),
            (
                format!("{}1", "-".repeat(n - 1)),
                format!("{}1", "-".repeat(n)),
            ),
            (
                format!("{}true", "not ".repeat(n - 1)),
                format!("{}true", "not ".repeat(n)),
            ),
            (
                format!("a{}", ".b".repeat(n - 1)),
                format!("a{}", ".b".repeat(n)),
            ),
        ] {
            assert!(parse(&ok).is_ok(), "{ok:.40}");
            assert!(
                parse(&over).unwrap_err().contains("limit is 200"),
                "{over:.40}"
            );
        }
    }
}
