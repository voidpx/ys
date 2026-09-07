use std::collections::HashMap;

// use crate::compiler::Expr::FnExpr;

// ===== Token Types =====

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    // Literals
    Integer(i64),
    Float(f64),
    StringLit(String),
    CharLit(char),
    Null,
    BoolLit(bool),
    // Identifier
    Ident(String),
    // Keywords
    Let, Const, If, Else, For, Continue, Break, Return, Fn, Try, Catch, Throw, Finally,
    Import, Export, As, Yield, Async, Await,
    // Operators
    Plus, Minus, Star, Slash, Percent,
    Eq, EqEq, BangEq,
    Lt, LtEq, Gt, GtEq,
    Amp, Pipe, Caret, Tilde,
    LtLt, GtGt, GtGtGt,
    And, Or, Not,
    PlusEq, MinusEq, StarEq, SlashEq, PercentEq,
    AmpEq, PipeEq, CaretEq, LtLtEq, GtGtEq,
    DotDot, Arrow, Question,
    // Delimiters
    LParen, RParen, LBrace, RBrace,
    LBracket, RBracket,
    Comma, Semicolon, Dot, Colon,
    // End
    Eof,
}

// ===== Lexer =====

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize
}

impl Lexer {
    fn new(source: &str) -> Self {
        Lexer { chars: source.chars().collect(), pos: 0, line: 1, col: 1 }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn advance(&mut self) -> char {
        let c = self.chars[self.pos];
        self.pos += 1;
        self.col += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        }
        c
    }

    fn tokenize(&mut self) -> Result<Vec<(Token, usize)>, String> {
        let mut tokens = Vec::new();
        loop {
            self.skip_ws_and_comments();
            let line = self.line;
            if self.pos >= self.chars.len() {
                tokens.push((Token::Eof, line));
                break;
            }
            let c = self.peek().unwrap();
            let tok = match c {
                '(' => { self.advance(); Token::LParen }
                ')' => { self.advance(); Token::RParen }
                '{' => { self.advance(); Token::LBrace }
                '}' => { self.advance(); Token::RBrace }
                '[' => { self.advance(); Token::LBracket }
                ']' => { self.advance(); Token::RBracket }
                ',' => { self.advance(); Token::Comma }
                ';' => { self.advance(); Token::Semicolon }
                '.' => {
                    self.advance();
                    if self.peek() == Some('.') { self.advance(); Token::DotDot }
                    else { Token::Dot }
                }
                '?' => { self.advance(); Token::Question }
                ':' => { self.advance(); Token::Colon }
                '+' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::PlusEq }
                    else { Token::Plus }
                }
                '-' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::MinusEq }
                    else { Token::Minus }
                }
                '*' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::StarEq }
                    else { Token::Star }
                }
                '/' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::SlashEq }
                    else { Token::Slash }
                }
                '%' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::PercentEq }
                    else { Token::Percent }
                }
                '~' => { self.advance(); Token::Tilde }
                '^' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::CaretEq }
                    else { Token::Caret }
                }
                '&' => {                    
                    self.advance(); 
                    if self.peek() == Some('&') { self.advance(); Token::And }
                    else if self.peek() == Some('=') { self.advance(); Token::AmpEq }
                    else { Token::Amp }
                 }
                '|' => { 
                    self.advance();
                    if self.peek() == Some('|') { self.advance(); Token::Or }
                    else if self.peek() == Some('=') { self.advance(); Token::PipeEq }
                    else { Token::Pipe }
                }
                '=' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::EqEq }
                    else if self.peek() == Some('>') { self.advance(); Token::Arrow }
                    else { Token::Eq }
                }
                '!' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::BangEq }
                    else { Token::Not }
                }
                '<' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::LtEq }
                    else if self.peek() == Some('<') {
                        self.advance();
                        if self.peek() == Some('=') { self.advance(); Token::LtLtEq }
                        else { Token::LtLt }
                    }
                    else { Token::Lt }
                }
                '>' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::GtEq }
                    else if self.peek() == Some('>') {
                        self.advance();
                        if self.peek() == Some('=') { self.advance(); Token::GtGtEq }
                        else if self.peek() == Some('>') { self.advance(); Token::GtGtGt }
                        else { Token::GtGt }
                    }
                    else { Token::Gt }
                }
                '"' => Token::StringLit(self.read_string()?),
                '\'' => Token::CharLit(self.read_char()?),
                c if c.is_ascii_digit() => self.read_number()?,
                c if c.is_ascii_alphabetic() || c == '_' => {
                    let ident = self.read_ident();
                    match ident.as_str() {
                        "let" => Token::Let, "const" => Token::Const,
                        "if" => Token::If, "else" => Token::Else,
                        "for" => Token::For, "continue" => Token::Continue,
                        "break" => Token::Break, "return" => Token::Return,
                        "fn" => Token::Fn, "null" => Token::Null,
                        "try" => Token::Try, "catch" => Token::Catch, "finally" => Token::Finally,
                        "import" => Token::Import, "export" => Token::Export, "throw" => Token::Throw,
                        "yield" => Token::Yield,
                        "async" => Token::Async, "await" => Token::Await,
                        "as" => Token::As,
                        "true" => Token::BoolLit(true), "false" => Token::BoolLit(false),
                        _ => Token::Ident(ident),
                    }
                }
                _ => return Err(format!("Unexpected character '{}' on line {}", c, line)),
            };
            tokens.push((tok, line));
        }
        Ok(tokens)
    }

    fn skip_ws_and_comments(&mut self) {
        while self.pos < self.chars.len() {
            let c = self.chars[self.pos];
            if c.is_whitespace() {
                self.advance();
            } else if c == '/' && self.pos + 1 < self.chars.len() && self.chars[self.pos + 1] == '/' {
                while self.pos < self.chars.len() && self.chars[self.pos] != '\n' {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn read_string(&mut self) -> Result<String, String> {
        let line = self.line;
        self.advance(); // consume opening "
        let mut s = String::new();
        loop {
            match self.peek() {
                None => return Err(format!("Unterminated string literal on line {}", line)),
                Some('"') => { self.advance(); return Ok(s); }
                Some('\\') => {
                    self.advance();
                    match self.peek() {
                        Some('n') => { self.advance(); s.push('\n'); }
                        Some('r') => { self.advance(); s.push('\r'); }
                        Some('t') => { self.advance(); s.push('\t'); }
                        Some('\\') => { self.advance(); s.push('\\'); }
                        Some('"') => { self.advance(); s.push('"'); }
                        Some('\'') => { self.advance(); s.push('\''); }
                        Some(c) => return Err(format!("Unknown escape '\\{}' on line {}", c, line)),
                        None => return Err(format!("Unterminated escape on line {}", line)),
                    }
                }
                Some(c) => { self.advance(); s.push(c); }
            }
        }
    }

    fn read_char(&mut self) -> Result<char, String> {
        let line = self.line;
        self.advance(); // consume opening '
        let c = match self.peek() {
            Some('\\') => {
                self.advance();
                match self.peek() {
                    Some('n') => { self.advance(); '\n' }
                    Some('r') => { self.advance(); '\r' }
                    Some('t') => { self.advance(); '\t' }
                    Some('\\') => { self.advance(); '\\' }
                    Some('\'') => { self.advance(); '\'' }
                    Some('"') => { self.advance(); '"' }
                    Some(c) => return Err(format!("Unknown char escape '\\{}' on line {}", c, line)),
                    None => return Err(format!("Unterminated char literal on line {}", line)),
                }
            }
            Some(c) => { self.advance(); c }
            None => return Err(format!("Unterminated char literal on line {}", line)),
        };
        if self.peek() != Some('\'') {
            return Err(format!("Expected closing quote for char literal on line {}", line));
        }
        self.advance();
        Ok(c)
    }

    fn read_number(&mut self) -> Result<Token, String> {
        let mut num = String::new();
        if self.peek() == Some('0') && self.pos + 1 < self.chars.len()
            && (self.chars[self.pos + 1] == 'x' || self.chars[self.pos + 1] == 'X')
        {
            self.advance(); self.advance(); // consume 0x
            while let Some(c) = self.peek() {
                if c.is_ascii_hexdigit() { num.push(self.advance()); } else { break; }
            }
            let val = u64::from_str_radix(&num, 16)
                .map_err(|e| format!("Invalid hex '0x{}': {}", num, e))?;
            return Ok(Token::Integer(val as i64));
        }
        let mut is_float = false;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() { num.push(self.advance()); }
            else if c == '.' && !is_float {
                // Check if the next char is also '.' (range operator `..`).
                // If so, don't consume the dot — let the main lexer emit DotDot.
                if self.pos + 1 < self.chars.len() && self.chars[self.pos + 1] == '.' {
                    break;
                }
                is_float = true; num.push(self.advance());
            }
            else { break; }
        }
        // Scientific notation: optional e/E followed by optional +/- and digits
        if let Some(c) = self.peek() {
            if c == 'e' || c == 'E' {
                is_float = true;
                num.push(self.advance()); // consume e/E
                if let Some(nc) = self.peek() {
                    if nc == '+' || nc == '-' {
                        num.push(self.advance());
                    }
                }
                let mut has_exp_digits = false;
                while let Some(nc) = self.peek() {
                    if nc.is_ascii_digit() {
                        num.push(self.advance());
                        has_exp_digits = true;
                    } else {
                        break;
                    }
                }
                if !has_exp_digits {
                    return Err(format!("Invalid float '{}': expected exponent digits", num));
                }
            }
        }
        if is_float {
            let val: f64 = num.parse().map_err(|e| format!("Invalid float '{}': {}", num, e))?;
            Ok(Token::Float(val))
        } else {
            let val: i64 = num.parse().map_err(|e| format!("Invalid integer '{}': {}", num, e))?;
            Ok(Token::Integer(val))
        }
    }

    fn read_ident(&mut self) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '_' { s.push(self.advance()); } else { break; }
        }
        s
    }
}

// ===== AST Types =====

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add, Sub, Mul, Div, Mod,
    Eq, NotEq, Lt, LtEq, Gt, GtEq,
    BitAnd, BitOr, BitXor, Shl, Shr, LogShr,
    And, Or
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOp { Neg, BitNot, Not }

#[derive(Debug, Clone)]
pub enum Expr {
    IntLit(i64),
    FloatLit(f64),
    StringLit(String),
    CharLit(char),
    NullLit,
    BoolLit(bool),
    Ident(String),
    Binary { op: BinOp, left: Box<Expr>, right: Box<Expr> },
    Unary { op: UnOp, operand: Box<Expr> },
    Call { callee: Box<Expr>, args: Vec<Expr> },
    ObjectLit(Vec<(String, Expr)>),
    ArrayLit(Vec<Expr>),
    Lambda { params: Vec<String>, body: Vec<Stmt> },
    FieldAccess { object: Box<Expr>, field: String },
    Ternary { condition: Box<Expr>, then_branch: Box<Expr>, else_branch: Box<Expr> },
    IndexAccess { object: Box<Expr>, index: Box<Expr> },
    ListComp { expr: Box<Expr>, var: String, var2: Option<String>, iterable: Box<Expr>, condition: Option<Box<Expr>>, is_range: bool, end: Option<Box<Expr>> },
    ObjectComp { key: Box<Expr>, value: Box<Expr>, var: String, var2: Option<String>, iterable: Box<Expr>, condition: Option<Box<Expr>> },
    Await(Box<Expr>),
    // FnExpr { name: String, params: Vec<String>, body: Vec<Stmt> },  // Closure/function expression
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let { name: String, value: Expr, line: usize },
    Const { name: String, value: Expr, line: usize },
    Assign { name: String, value: Expr, line: usize },
    FieldAssign { object: Expr, field: String, value: Expr, line: usize },
    IndexAssign { object: Expr, index: Expr, value: Expr, line: usize },
    If {
        condition: Expr,
        then_block: Vec<Stmt>,
        else_if_blocks: Vec<(Expr, Vec<Stmt>)>,
        else_block: Option<Vec<Stmt>>,
        line: usize,
    },
    For {
        var: String,
        var2: Option<String>, // second variable (for k,v in object)
        start: Expr,          // start for range, or collection for iteration
        end: Option<Expr>,    // end for range, or None for iteration/infinite
        is_range: bool,       // true if range loop, false if iterating collection
        body: Vec<Stmt>,
        line: usize,
    },
    Return { value: Option<Expr>, line: usize },
    Break { line: usize },
    Continue { line: usize },
    ExprStmt { expr: Expr, line: usize },
    FnDecl { name: String, params: Vec<String>, body: Vec<Stmt>, line: usize, is_async: bool },
    Import { names: Vec<String>, module: String, line: usize },
    ImportModule { path: String, alias: String, line: usize },
    Export { name: String, params: Vec<String>, body: Vec<Stmt>, line: usize },
    Try {
        try_block: Vec<Stmt>,
        catch_block: Option<(String, Vec<Stmt>)>, // variable name and block
        finally_block: Option<Vec<Stmt>>,
        line: usize,
    },
    Throw { expr: Expr, line: usize },
    Yield { line: usize },
}

// ===== Parser =====

struct Parser {
    tokens: Vec<(Token, usize)>,
    pos: usize,
}

impl Parser {
    fn new(tokens: Vec<(Token, usize)>) -> Self {
        Parser { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token { &self.tokens[self.pos].0 }
    fn line(&self) -> usize { self.tokens[self.pos].1 }

    fn advance(&mut self) -> (Token, usize) {
        let t = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() { self.pos += 1; }
        t
    }

    fn expect(&mut self, expected: &Token) -> Result<usize, String> {
        let line = self.line();
        if self.peek() == expected {
            self.advance();
            Ok(line)
        } else {
            Err(format!("Expected {:?}, got {:?} on line {}", expected, self.peek(), line))
        }
    }

    /// Optionally consume a semicolon if present.
    fn skip_semi(&mut self) {
        if *self.peek() == Token::Semicolon {
            self.advance();
        }
    }

    fn expect_ident(&mut self) -> Result<String, String> {
        let line = self.line();
        if let Token::Ident(_) = self.peek() {
            if let (Token::Ident(name), _) = self.advance() { Ok(name) }
            else { unreachable!() }
        } else {
            Err(format!("Expected identifier, got {:?} on line {}", self.peek(), line))
        }
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        while *self.peek() != Token::Eof {
            stmts.extend(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Vec<Stmt>, String> {
        match self.peek().clone() {
            Token::Fn => Ok(vec![self.parse_fn_decl(false)?]),
            Token::Async => {
                self.advance();
                if *self.peek() == Token::Fn {
                    Ok(vec![self.parse_fn_decl(true)?])
                } else {
                    let expr = self.parse_await_expr()?;
                    self.skip_semi();
                    Ok(vec![Stmt::ExprStmt { expr, line: self.line() }])
                }
            }
            Token::Export => Ok(vec![self.parse_export()?]),
            Token::Import => Ok(vec![self.parse_import()?]),
            Token::Let => self.parse_let(),
            Token::Const => self.parse_const(),
            Token::If => Ok(vec![self.parse_if()?]),
            Token::For => Ok(vec![self.parse_for()?]),
            Token::Return => Ok(vec![self.parse_return()?]),
            Token::Try => Ok(vec![self.parse_try()?]),
            Token::Break => { let line = self.line(); self.advance(); self.skip_semi(); Ok(vec![Stmt::Break { line }]) }
            Token::Continue => { let line = self.line(); self.advance(); self.skip_semi(); Ok(vec![Stmt::Continue { line }]) }
            Token::Throw => Ok(vec![self.parse_throw()?]),
            Token::Yield => {
                let line = self.line();
                self.advance();
                self.skip_semi();
                Ok(vec![Stmt::Yield { line }])
            }
            _ => Ok(vec![self.parse_assign_or_expr_stmt(true)?]),
        }
    }

    fn parse_throw(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume throw
        let expr = self.parse_expr()?;
        self.skip_semi();
        Ok(Stmt::Throw { expr, line })
    }

    fn parse_fn_decl(&mut self, is_async: bool) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume fn
        let name = self.expect_ident()?;
        self.expect(&Token::LParen)?;
        let mut params = Vec::new();
        if *self.peek() != Token::RParen {
            params.push(self.expect_ident()?);
            while *self.peek() == Token::Comma {
                self.advance();
                params.push(self.expect_ident()?);
            }
        }
        self.expect(&Token::RParen)?;
        let body = self.parse_block()?;
        Ok(Stmt::FnDecl { name, params, body, line, is_async })
    }

    fn parse_export(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume export
        self.expect(&Token::Fn)?;
        let name = self.expect_ident()?;
        self.expect(&Token::LParen)?;
        let mut params = Vec::new();
        if *self.peek() != Token::RParen {
            params.push(self.expect_ident()?);
            while *self.peek() == Token::Comma {
                self.advance();
                params.push(self.expect_ident()?);
            }
        }
        self.expect(&Token::RParen)?;
        let body = self.parse_block()?;
        Ok(Stmt::Export { name, params, body, line })
    }

    fn parse_import(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume `import`

        // Check for module-as syntax: import "path" as alias
        // or: import ident as alias
        if matches!(self.peek(), Token::StringLit(_)) || *self.peek() == Token::As {
            // If `as` appears first, it must be an ident-as syntax.
            // Actually, only string-lit-as makes sense.
        }
        if matches!(self.peek(), Token::StringLit(_)) {
            // Peek ahead: if followed by `as`, it's module-as import.
            let path = if let (Token::StringLit(s), _) = self.advance() { s } else { unreachable!() };
            if *self.peek() == Token::As {
                self.advance(); // consume `as`
                let alias = self.expect_ident()?;
                self.skip_semi();
                return Ok(Stmt::ImportModule { path, alias, line });
            }
            // Fell through — string alone isn't valid; fall back to error below.
            return Err(format!("Expected 'as' after module path on line {}", self.line()));
        }

        // Original named-import syntax: import { names } from module
        self.expect(&Token::LBrace)?;
        let mut names = Vec::new();
        if *self.peek() != Token::RBrace {
            names.push(self.expect_ident()?);
            while *self.peek() == Token::Comma {
                self.advance();
                names.push(self.expect_ident()?);
            }
        }
        self.expect(&Token::RBrace)?;
        // expect "from" keyword, then module name
        let from_name = self.expect_ident()?;
        if from_name != "from" {
            return Err(format!("Expected 'from' after import names, got '{}' on line {}", from_name, self.line()));
        }
        let module = match self.peek() {
            Token::Ident(_) => {
                if let (Token::Ident(m), _) = self.advance() { m } else { unreachable!() }
            }
            Token::StringLit(_) => {
                if let (Token::StringLit(m), _) = self.advance() { m } else { unreachable!() }
            }
            _ => {
                return Err(format!("Expected module name after 'from', got {:?} on line {}", self.peek(), self.line()));
            }
        };
        self.skip_semi();
        Ok(Stmt::Import { names, module, line })
    }

    fn parse_let(&mut self) -> Result<Vec<Stmt>, String> {
        let let_line = self.line();
        self.advance(); // consume let
        let mut stmts = Vec::new();
        loop {
            let name = self.expect_ident()?;
            self.expect(&Token::Eq)?;
            let value = self.parse_expr()?;
            stmts.push(Stmt::Let { name, value, line: let_line });
            if *self.peek() != Token::Comma { break; }
            self.advance(); // consume comma
        }
        self.skip_semi();
        Ok(stmts)
    }

    fn parse_const(&mut self) -> Result<Vec<Stmt>, String> {
        let const_line = self.line();
        self.advance(); // consume const
        let mut stmts = Vec::new();
        loop {
            let name = self.expect_ident()?;
            self.expect(&Token::Eq)?;
            let value = self.parse_expr()?;
            stmts.push(Stmt::Const { name, value, line: const_line });
            if *self.peek() != Token::Comma { break; }
            self.advance(); // consume comma
        }
        self.skip_semi();
        Ok(stmts)
    }

    fn parse_if(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume if
        let condition = self.parse_expr()?;
        let then_block = self.parse_stmt_or_block()?;
        let mut else_if_blocks = Vec::new();
        let mut else_block = None;
        while *self.peek() == Token::Else {
            self.advance(); // consume else
            if *self.peek() == Token::If {
                self.advance(); // consume if
                let cond = self.parse_expr()?;
                let block = self.parse_stmt_or_block()?;
                else_if_blocks.push((cond, block));
            } else {
                else_block = Some(self.parse_stmt_or_block()?);
                break;
            }
        }
        Ok(Stmt::If { condition, then_block, else_if_blocks, else_block, line })
    }

    /// Parse either a `{ ... }` block or a single statement (for if/else branches).
    fn parse_stmt_or_block(&mut self) -> Result<Vec<Stmt>, String> {
        if *self.peek() == Token::LBrace {
            self.parse_block()
        } else {
            self.parse_stmt()
        }
    }

    fn parse_for(&mut self) -> Result<Stmt, String> {
        let for_line = self.line();
        self.advance(); // consume for
        // Infinite loop: `for { ... }`
        if *self.peek() == Token::LBrace {
            let body = self.parse_block()?;
            return Ok(Stmt::For {
                var: String::new(),
                var2: None,
                start: Expr::IntLit(0),
                end: None,
                is_range: false,
                body,
                line: for_line,
            });
        }

        let var = self.expect_ident()?;

        // Check for `k, v in` (object iteration)
        let var2 = if *self.peek() == Token::Comma {
            self.advance(); // consume comma
            Some(self.expect_ident()?)
        } else {
            None
        };

        // expect "in"
        let in_name = self.expect_ident()?;
        if in_name != "in" {
            return Err(format!("Expected 'in' after loop variable, got '{}' on line {}", in_name, self.line()));
        }

        let start = self.parse_expr()?;

        // Check if it's a range (`..`) or collection iteration (`{`)
        if *self.peek() == Token::DotDot {
            self.advance(); // consume ..
            let end = if *self.peek() == Token::LBrace {
                None // infinite range: `for i in 0.. { ... }`
            } else {
                Some(self.parse_expr()?)
            };
            let body = if *self.peek() == Token::LBrace {
                self.parse_block()?
            } else {
                // single statement loop body
                self.parse_stmt()?
            };
            Ok(Stmt::For { var, var2: None, start, end, is_range: true, body, line: for_line })
        } else {
            // Collection iteration: `for e in expr { ... }` or `for k, v in expr { ... }`
            let body = if *self.peek() == Token::LBrace {
                self.parse_block()?
            } else {
                // single statement loop body
                self.parse_stmt()?
            };
            if var2.is_some() {
                Ok(Stmt::For { var, var2, start, end: None, is_range: false, body, line: for_line })
            } else {
                Ok(Stmt::For { var, var2: None, start, end: None, is_range: false, body, line: for_line })
            }
        }
    }

    fn parse_return(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume return
        if *self.peek() == Token::Semicolon {
            self.advance();
            Ok(Stmt::Return { value: None, line })
        } else {
            let expr = self.parse_expr()?;
            self.skip_semi();
            Ok(Stmt::Return { value: Some(expr), line })
        }
    }

    fn parse_try(&mut self) -> Result<Stmt, String> {
        let try_line = self.line();
        self.advance(); // consume try
        let try_block = self.parse_block()?;
        
        let mut catch_block = None;
        let mut finally_block = None;
        
        // Parse optional catch block
        if *self.peek() == Token::Catch {
            self.advance(); // consume catch
            self.expect(&Token::LParen)?;
            let var_name = self.expect_ident()?;
            self.expect(&Token::RParen)?;
            let block = self.parse_block()?;
            catch_block = Some((var_name, block));
        }
        
        // Parse optional finally block
        if *self.peek() == Token::Finally {
            self.advance(); // consume finally
            finally_block = Some(self.parse_block()?);
        }
        
        if catch_block.is_none() && finally_block.is_none() {
            return Err(format!("try block must have catch or finally on line {}", self.line()));
        }
        
        Ok(Stmt::Try {
            try_block,
            catch_block,
            finally_block,
            line: try_line,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect(&Token::LBrace)?;
        let mut stmts = Vec::new();
        while *self.peek() != Token::RBrace {
            if *self.peek() == Token::Eof {
                return Err(format!("Unterminated block, expected '}}' on line {}", self.line()));
            }
            stmts.extend(self.parse_stmt()?);
        }
        self.expect(&Token::RBrace)?;
        Ok(stmts)
    }

    fn parse_assign_or_expr_stmt(&mut self, expect_semi: bool) -> Result<Stmt, String> {
        let line = self.line();
        let expr = self.parse_expr()?;

        // Check for assignment or compound assignment.
        let assign_op: Option<Option<BinOp>> = match self.peek() {
            Token::Eq => { self.advance(); Some(None) }
            Token::PlusEq => { self.advance(); Some(Some(BinOp::Add)) }
            Token::MinusEq => { self.advance(); Some(Some(BinOp::Sub)) }
            Token::StarEq => { self.advance(); Some(Some(BinOp::Mul)) }
            Token::SlashEq => { self.advance(); Some(Some(BinOp::Div)) }
            Token::AmpEq => { self.advance(); Some(Some(BinOp::BitAnd)) }
            Token::PipeEq => { self.advance(); Some(Some(BinOp::BitOr)) }
            Token::CaretEq => { self.advance(); Some(Some(BinOp::BitXor)) }
            Token::LtLtEq => { self.advance(); Some(Some(BinOp::Shl)) }
            Token::GtGtEq => { self.advance(); Some(Some(BinOp::Shr)) }
            Token::PercentEq => { self.advance(); Some(Some(BinOp::Mod)) }
            _ => None,
        };

        match assign_op {
            Some(None) => {
                // plain `=`
                let value = self.parse_expr()?;
                if expect_semi { self.skip_semi(); }
                match expr {
                    Expr::Ident(name) => Ok(Stmt::Assign { name, value, line }),
                    Expr::FieldAccess { object, field } => {
                        Ok(Stmt::FieldAssign { object: *object, field, value, line })
                    }
                    Expr::IndexAccess { object, index } => {
                        Ok(Stmt::IndexAssign { object: *object, index: *index, value, line })
                    }
                    _ => Err(format!("Invalid assignment target on line {}", self.line())),
                }
            }
            Some(Some(binop)) => {
                // compound like `+=` — desugar: x += v  →  x = x + v
                let value = self.parse_expr()?;
                if expect_semi { self.skip_semi(); }
                match expr {
                    Expr::Ident(name) => {
                        let desugared = Expr::Binary {
                            op: binop,
                            left: Box::new(Expr::Ident(name.clone())),
                            right: Box::new(value),
                        };
                        Ok(Stmt::Assign { name, value: desugared, line })
                    }
                    Expr::FieldAccess { object, field } => {
                        let desugared = Expr::Binary {
                            op: binop,
                            left: Box::new(Expr::FieldAccess { object: object.clone(), field: field.clone() }),
                            right: Box::new(value),
                        };
                        Ok(Stmt::FieldAssign { object: *object, field, value: desugared, line })
                    }
                    _ => Err(format!("Invalid assignment target on line {}", self.line())),
                }
            }
            None => {
                // no assignment — it's an expression statement
                if expect_semi { self.skip_semi(); }
                Ok(Stmt::ExprStmt { expr, line })
            }
        }
    }

    // ---- Expression Parsing (Precedence Climbing) ----

    fn parse_expr(&mut self) -> Result<Expr, String> { self.parse_ternary() }

    /// Ternary: `condition ? then_branch : else_branch`
    fn parse_ternary(&mut self) -> Result<Expr, String> {
        let condition = self.parse_or()?;
        if *self.peek() == Token::Question {
            self.advance(); // consume ?
            let then_branch = self.parse_ternary()?;
            self.expect(&Token::Colon)?;
            let else_branch = self.parse_ternary()?;
            Ok(Expr::Ternary {
                condition: Box::new(condition),
                then_branch: Box::new(then_branch),
                else_branch: Box::new(else_branch),
            })
        } else {
            Ok(condition)
        }
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_and()?;
        while *self.peek() == Token::Or {
            self.advance();
            let right = self.parse_and()?;
            left = Expr::Binary { op: BinOp::Or, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitor()?;
        while *self.peek() == Token::And {
            self.advance();
            let right = self.parse_bitor()?;
            left = Expr::Binary { op: BinOp::And, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }
    
    fn parse_bitor(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitxor()?;
        while *self.peek() == Token::Pipe {
            self.advance();
            let right = self.parse_bitxor()?;
            left = Expr::Binary { op: BinOp::BitOr, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_bitxor(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitand()?;
        while *self.peek() == Token::Caret {
            self.advance();
            let right = self.parse_bitand()?;
            left = Expr::Binary { op: BinOp::BitXor, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_bitand(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_equality()?;
        while *self.peek() == Token::Amp {
            self.advance();
            let right = self.parse_equality()?;
            left = Expr::Binary { op: BinOp::BitAnd, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_equality(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_comparison()?;
        loop {
            let op = match self.peek() {
                Token::EqEq => BinOp::Eq,
                Token::BangEq => BinOp::NotEq,
                _ => break,
            };
            self.advance();
            let right = self.parse_comparison()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_shift()?;
        loop {
            let op = match self.peek() {
                Token::Lt => BinOp::Lt,
                Token::LtEq => BinOp::LtEq,
                Token::Gt => BinOp::Gt,
                Token::GtEq => BinOp::GtEq,
                _ => break,
            };
            self.advance();
            let right = self.parse_shift()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_shift(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_additive()?;
        loop {
            let op = match self.peek() {
                Token::LtLt => BinOp::Shl,
                Token::GtGt => BinOp::Shr,
                Token::GtGtGt => BinOp::LogShr,
                _ => break,
            };
            self.advance();
            let right = self.parse_additive()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_additive(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek() {
                Token::Plus => BinOp::Add,
                Token::Minus => BinOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.parse_multiplicative()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Token::Star => BinOp::Mul,
                Token::Slash => BinOp::Div,
                Token::Percent => BinOp::Mod,
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_await_expr(&mut self) -> Result<Expr, String> {
        self.advance(); // consume await
        let expr = self.parse_unary()?;
        Ok(Expr::Await(Box::new(expr)))
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        if *self.peek() == Token::Await { return self.parse_await_expr(); }
        match self.peek() {
            Token::Minus => {
                self.advance();
                let operand = self.parse_unary()?;
                // Constant fold negative literals
                match operand {
                    Expr::IntLit(n) => Ok(Expr::IntLit(-n)),
                    Expr::FloatLit(f) => Ok(Expr::FloatLit(-f)),
                    _ => Ok(Expr::Unary { op: UnOp::Neg, operand: Box::new(operand) }),
                }
            }
            Token::Tilde => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary { op: UnOp::BitNot, operand: Box::new(operand) })
            }
            Token::Not => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary { op: UnOp::Not, operand: Box::new(operand) })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek() {
                Token::Dot => {
                    self.advance();
                    let field = self.expect_ident()?;
                    expr = Expr::FieldAccess { object: Box::new(expr), field };
                }
                Token::LParen => {
                    self.advance(); // consume (
                    let mut args = Vec::new();
                    if *self.peek() != Token::RParen {
                        args.push(self.parse_expr()?);
                        while *self.peek() == Token::Comma {
                            self.advance();
                            args.push(self.parse_expr()?);
                        }
                    }
                    self.expect(&Token::RParen)?;
                    expr = Expr::Call { callee: Box::new(expr), args };
                }
                Token::LBracket => {
                    self.advance(); // consume [
                    let index = self.parse_expr()?;
                    self.expect(&Token::RBracket)?;
                    expr = Expr::IndexAccess { object: Box::new(expr), index: Box::new(index) };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let line = self.line();
        match self.peek().clone() {
            Token::Integer(n) => { self.advance(); Ok(Expr::IntLit(n)) }
            Token::Float(f) => { self.advance(); Ok(Expr::FloatLit(f)) }
            Token::StringLit(s) => { self.advance(); Ok(Expr::StringLit(s)) }
            Token::CharLit(c) => { self.advance(); Ok(Expr::CharLit(c)) }
            Token::Null => { self.advance(); Ok(Expr::NullLit) }
            Token::BoolLit(b) => { self.advance(); Ok(Expr::BoolLit(b)) }
            Token::Ident(name) => { self.advance(); Ok(Expr::Ident(name)) }
            Token::Fn => {
                self.advance(); // consume fn
                self.expect(&Token::LParen)?;
                let mut params = Vec::new();
                if *self.peek() != Token::RParen {
                    params.push(self.expect_ident()?);
                    while *self.peek() == Token::Comma {
                        self.advance();
                        params.push(self.expect_ident()?);
                    }
                }
                self.expect(&Token::RParen)?;
                let body = if *self.peek() == Token::LBrace {
                    self.parse_block()?
                } else {
                    let expr = self.parse_expr()?;
                    vec![Stmt::Return { value: Some(expr), line }]
                };
                Ok(Expr::Lambda { params, body })
            }
            Token::LParen => {
                self.advance(); // consume (
                // Only try lambda if content looks like params: starts with ident or is `)`.
                if matches!(self.peek(), Token::Ident(_)) || *self.peek() == Token::RParen {
                    let saved_pos = self.pos;
                    let mut params = Vec::new();
                    let mut ok = true;
                    if *self.peek() != Token::RParen {
                        // Try to parse comma-separated idents.
                        loop {
                            match self.peek() {
                                Token::Ident(_) => {
                                    if let Token::Ident(p) = self.advance().0 { params.push(p); }
                                    else { ok = false; break; }
                                    if *self.peek() == Token::Comma { self.advance(); continue; }
                                    break;
                                }
                                _ => { ok = false; break; }
                            }
                        }
                    }
                    if ok && *self.peek() == Token::RParen {
                        self.advance(); // consume )
                        if *self.peek() == Token::Arrow {
                            self.advance(); // consume =>
                            let body = if *self.peek() == Token::LBrace {
                                self.parse_block()?
                            } else {
                                let expr = self.parse_expr()?;
                                let line = self.line();
                                vec![Stmt::Return { value: Some(expr), line }]
                            };
                            return Ok(Expr::Lambda { params, body });
                        }
                    }
                    // Not a lambda — rewind.
                    self.pos = saved_pos;
                }
                // Parse as parenthesized expression.
                let expr = self.parse_expr()?;
                self.expect(&Token::RParen)?;
                Ok(expr)
            }
            Token::LBrace => self.parse_object_lit(),
            Token::LBracket => self.parse_array_lit(),
            _ => Err(format!("Unexpected token {:?} on line {}", self.peek(), line)),
        }
    }

    fn parse_object_lit(&mut self) -> Result<Expr, String> {
        self.advance(); // consume {
        if *self.peek() == Token::RBrace {
            self.advance();
            return Ok(Expr::ObjectLit(Vec::new()));
        }
        // Parse first key: key can be an ident (for regular object) or an expression (for comprehension).
        // Try parsing as ident first; if followed by ':', we have a key:value pair.
        let first_key = self.expect_ident()?;
        self.expect(&Token::Colon)?;
        let first_value = self.parse_expr()?;
        // Object comprehension: {key_expr: value_expr for var in iterable} or with if guard
        if *self.peek() == Token::For {
            self.advance(); // consume for
            let var = self.expect_ident()?;
            // Check for `k, v in` (object iteration with two vars)
            let var2 = if *self.peek() == Token::Comma {
                self.advance();
                Some(self.expect_ident()?)
            } else {
                None
            };
            let in_name = self.expect_ident()?;
            if in_name != "in" {
                return Err(format!("Expected 'in' after loop variable, got '{}' on line {}", in_name, self.line()));
            }
            let iterable = self.parse_expr()?;
            let condition = if *self.peek() == Token::If {
                self.advance();
                Some(Box::new(self.parse_expr()?))
            } else {
                None
            };
            self.expect(&Token::RBrace)?;
            Ok(Expr::ObjectComp {
                key: Box::new(Expr::Ident(first_key)),
                value: Box::new(first_value),
                var,
                var2,
                iterable: Box::new(iterable),
                condition,
            })
        } else {
            // Regular object literal
            let mut fields = vec![(first_key, first_value)];
            while *self.peek() == Token::Comma {
                self.advance();
                if *self.peek() == Token::RBrace { break; } // trailing comma
                let key = self.expect_ident()?;
                self.expect(&Token::Colon)?;
                let value = self.parse_expr()?;
                fields.push((key, value));
            }
            self.expect(&Token::RBrace)?;
            Ok(Expr::ObjectLit(fields))
        }
    }

    fn parse_array_lit(&mut self) -> Result<Expr, String> {
        self.advance(); // consume [
        if *self.peek() == Token::RBracket {
            self.advance();
            return Ok(Expr::ArrayLit(Vec::new()));
        }
        let first = self.parse_expr()?;
        // List comprehension: [expr for var in iterable] or [expr for var in iterable if cond]
        if *self.peek() == Token::For {
            self.advance(); // consume for
            let var = self.expect_ident()?;
            // Check for `k, v in` (object iteration with two vars)
            let var2 = if *self.peek() == Token::Comma {
                self.advance();
                Some(self.expect_ident()?)
            } else {
                None
            };
            let in_name = self.expect_ident()?;
            if in_name != "in" {
                return Err(format!("Expected 'in' after loop variable, got '{}' on line {}", in_name, self.line()));
            }
            let iterable = self.parse_expr()?;
            // Check for range comprehension: [expr for var in start..end]
            let (is_range, end) = if *self.peek() == Token::DotDot {
                self.advance(); // consume ..
                let end = if *self.peek() == Token::RBracket || *self.peek() == Token::If {
                    // don't allow infinite range comprehension without an end expression
                    return Err(format!("Expected expression after '..' in range comprehension, got '{:?}' on line {}", self.peek(), self.line()));
                } else {
                    Some(Box::new(self.parse_expr()?))
                };
                (true, end)
            } else {
                (false, None)
            };
            let condition = if *self.peek() == Token::If {
                self.advance(); // consume if
                Some(Box::new(self.parse_expr()?))
            } else {
                None
            };
            self.expect(&Token::RBracket)?;
            Ok(Expr::ListComp {
                expr: Box::new(first),
                var,
                var2,
                iterable: Box::new(iterable),
                condition,
                is_range,
                end,
            })
        } else {
            // Regular array literal
            let mut elems = vec![first];
            while *self.peek() == Token::Comma {
                self.advance();
                if *self.peek() == Token::RBracket { break; } // trailing comma
                elems.push(self.parse_expr()?);
            }
            self.expect(&Token::RBracket)?;
            Ok(Expr::ArrayLit(elems))
        }
    }
}

// ===== Code Generator =====

#[derive(Debug, Clone, Copy)]
enum VarRef {
    Local(usize),
    Upvalue(usize),
}

struct VarInfo {
    slot: usize,
    is_const: bool,
}

struct Scope {  
    vars: Vec<HashMap<String, VarInfo>>,
    next_slot: usize,
    loop_stack: Vec<(String, String)>,
    /// Variables captured from enclosing scopes, in order (upvalue slot index = position).
    captures: Vec<String>,
}

impl Scope {
    fn new() -> Self {
        Scope {vars: vec![HashMap::new()], next_slot: 0, loop_stack: Vec::new(), captures: Vec::new() }
    }

    fn with_params(params: &[String]) -> Self {
        let mut map = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            map.insert(p.clone(), VarInfo { slot: i, is_const: false});
        }
        Scope {
            vars: vec![map],
            next_slot: params.len(),
            loop_stack: Vec::new(),
            captures: Vec::new(),
        }
    }

    fn push(&mut self) { self.vars.push(HashMap::new()); }
    fn pop(&mut self) { self.vars.pop(); }

    fn declare(&mut self, name: &str, is_const: bool) -> Result<usize, String> {
        if self.vars.last().unwrap().contains_key(name) {
            return Err(format!("Variable '{}' already declared in this scope", name));
        }
        let slot = self.next_slot;
        self.next_slot += 1;
        self.vars.last_mut().unwrap().insert(name.to_string(), VarInfo { slot, is_const });
        Ok(slot)
    }

    /// Declare an anonymous temporary variable (used by codegen for internal slots).
    fn declare_temp(&mut self) -> Result<usize, String> {
        let name = format!("__tmp_{}", self.next_slot);
        self.declare(&name, false)
    }

    /// Look up a variable, returning whether it's a local slot or an upvalue index.
    fn lookup(&self, name: &str) -> Option<VarRef> {
        for scope in self.vars.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(VarRef::Local(info.slot));
            }
        }
        // Check captures from enclosing functions
        if let Some(idx) = self.captures.iter().position(|c| c == name) {
            return Some(VarRef::Upvalue(idx));
        }
        None
    }

    /// Look up a variable's const status (doesn't care about local vs upvalue).
    fn is_const(&self, name: &str) -> bool {
        for scope in self.vars.iter().rev() {
            if let Some(info) = scope.get(name) {
                return info.is_const;
            }
        }
        false
    }
}

// ---- Capture analysis for closures ----

/// Result of analysing one function's free variables and nested captures.
#[derive(Debug, Clone)]
struct FnCaptures {
    captures: Vec<String>,                  // ordered upvalue slots
}

/// Scope-aware capture analysis.
///
/// The analyzer maintains a stack of lexical scopes (a set of names declared in
/// each scope). A reference resolves to the innermost scope that declares it;
/// if no scope declares it (and it isn't a builtin), it becomes a captured
/// upvalue. This correctly handles shadowing — e.g. a `for i` loop variable does
/// not shadow an outer `i` in code that appears after the loop.
type ScopeSet = std::collections::HashSet<String>;

/// Check whether `name` is declared in any active scope (innermost first).
fn is_declared(scopes: &[ScopeSet], name: &str) -> bool {
    scopes.iter().rev().any(|s| s.contains(name))
}

/// Record `name` as a captured free variable (unless it's a builtin or already recorded).
fn record_capture(captures: &mut Vec<String>, name: &str) {
    if !crate::builtin::NATIVE_FUNCTIONS.contains_key(name)
        && !captures.iter().any(|c| c == name)
    {
        captures.push(name.to_string());
    }
}

fn analyze_stmts(stmts: &[Stmt], scopes: &mut Vec<ScopeSet>, captures: &mut Vec<String>) {
    for stmt in stmts {
        analyze_stmt(stmt, scopes, captures);
    }
}

fn analyze_stmt(stmt: &Stmt, scopes: &mut Vec<ScopeSet>, captures: &mut Vec<String>) {
    match stmt {
        Stmt::Let { name, value, .. } | Stmt::Const { name, value, .. } => {
            // The initializer is evaluated before the binding exists.
            analyze_expr(value, scopes, captures);
            scopes.last_mut().unwrap().insert(name.clone());
        }
        Stmt::Assign { name, value, .. } => {
            if !is_declared(scopes, name) {
                record_capture(captures, name);
            }
            analyze_expr(value, scopes, captures);
        }
        Stmt::FieldAssign { object, value, .. } => {
            analyze_expr(object, scopes, captures);
            analyze_expr(value, scopes, captures);
        }
        Stmt::IndexAssign { object, index, value, .. } => {
            analyze_expr(object, scopes, captures);
            analyze_expr(index, scopes, captures);
            analyze_expr(value, scopes, captures);
        }
        Stmt::If { condition, then_block, else_if_blocks, else_block, .. } => {
            analyze_expr(condition, scopes, captures);
            scopes.push(ScopeSet::new());
            analyze_stmts(then_block, scopes, captures);
            scopes.pop();
            for (cond, block) in else_if_blocks {
                analyze_expr(cond, scopes, captures);
                scopes.push(ScopeSet::new());
                analyze_stmts(block, scopes, captures);
                scopes.pop();
            }
            if let Some(block) = else_block {
                scopes.push(ScopeSet::new());
                analyze_stmts(block, scopes, captures);
                scopes.pop();
            }
        }
        Stmt::For { var, var2, start, end, body, .. } => {
            analyze_expr(start, scopes, captures);
            if let Some(e) = end { analyze_expr(e, scopes, captures); }
            scopes.push(ScopeSet::new());
            if !var.is_empty() { scopes.last_mut().unwrap().insert(var.clone()); }
            if let Some(v2) = var2 { scopes.last_mut().unwrap().insert(v2.clone()); }
            analyze_stmts(body, scopes, captures);
            scopes.pop();
        }
        Stmt::Return { value, .. } => {
            if let Some(e) = value { analyze_expr(e, scopes, captures); }
        }
        Stmt::ExprStmt { expr, .. } => analyze_expr(expr, scopes, captures),
        Stmt::FnDecl { name, params, body, .. } => {
            scopes.last_mut().unwrap().insert(name.clone());
            let child = analyze_fn(params, body);
            for cap in &child.captures {
                if !is_declared(scopes, cap) {
                    record_capture(captures, cap);
                }
            }
        }
        Stmt::Import { names, .. } => {
            for n in names { scopes.last_mut().unwrap().insert(n.clone()); }
        }
        Stmt::ImportModule { alias, .. } => {
            if !alias.is_empty() { scopes.last_mut().unwrap().insert(alias.clone()); }
        }
        Stmt::Export { name, params, body, .. } => {
            scopes.last_mut().unwrap().insert(name.clone());
            let child = analyze_fn(params, body);
            for cap in &child.captures {
                if !is_declared(scopes, cap) {
                    record_capture(captures, cap);
                }
            }
        }
        Stmt::Try { try_block, catch_block, finally_block, .. } => {
            scopes.push(ScopeSet::new());
            analyze_stmts(try_block, scopes, captures);
            scopes.pop();
            if let Some((var, block)) = catch_block {
                scopes.push(ScopeSet::new());
                scopes.last_mut().unwrap().insert(var.clone());
                analyze_stmts(block, scopes, captures);
                scopes.pop();
            }
            if let Some(block) = finally_block {
                scopes.push(ScopeSet::new());
                analyze_stmts(block, scopes, captures);
                scopes.pop();
            }
        }
        Stmt::Throw { expr, .. } => analyze_expr(expr, scopes, captures),
        Stmt::Yield { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

fn analyze_expr(expr: &Expr, scopes: &mut Vec<ScopeSet>, captures: &mut Vec<String>) {
    match expr {
        Expr::Ident(name) => {
            if !is_declared(scopes, name) {
                record_capture(captures, name);
            }
        }
        Expr::Binary { left, right, .. } => {
            analyze_expr(left, scopes, captures);
            analyze_expr(right, scopes, captures);
        }
        Expr::Unary { operand, .. } => analyze_expr(operand, scopes, captures),
        Expr::Await(expr) => analyze_expr(expr, scopes, captures),
        Expr::Call { callee, args } => {
            analyze_expr(callee, scopes, captures);
            for a in args { analyze_expr(a, scopes, captures); }
        }
        Expr::ObjectLit(fields) => {
            for (_, v) in fields { analyze_expr(v, scopes, captures); }
        }
        Expr::ArrayLit(elems) => {
            for e in elems { analyze_expr(e, scopes, captures); }
        }
        Expr::FieldAccess { object, .. } => analyze_expr(object, scopes, captures),
        Expr::IndexAccess { object, index } => {
            analyze_expr(object, scopes, captures);
            analyze_expr(index, scopes, captures);
        }
        Expr::Ternary { condition, then_branch, else_branch } => {
            analyze_expr(condition, scopes, captures);
            analyze_expr(then_branch, scopes, captures);
            analyze_expr(else_branch, scopes, captures);
        }
        Expr::ListComp { expr: inner, var, var2, iterable, condition, end, .. } => {
            analyze_expr(iterable, scopes, captures);
            if let Some(e) = end { analyze_expr(e, scopes, captures); }
            if let Some(cond) = condition { analyze_expr(cond, scopes, captures); }
            scopes.push(ScopeSet::new());
            scopes.last_mut().unwrap().insert(var.clone());
            if let Some(v2) = var2 { scopes.last_mut().unwrap().insert(v2.clone()); }
            analyze_expr(inner, scopes, captures);
            scopes.pop();
        }
        Expr::ObjectComp { key, value, var, var2, iterable, condition } => {
            analyze_expr(iterable, scopes, captures);
            if let Some(cond) = condition { analyze_expr(cond, scopes, captures); }
            scopes.push(ScopeSet::new());
            scopes.last_mut().unwrap().insert(var.clone());
            if let Some(v2) = var2 { scopes.last_mut().unwrap().insert(v2.clone()); }
            analyze_expr(key, scopes, captures);
            analyze_expr(value, scopes, captures);
            scopes.pop();
        }
        Expr::Lambda { params, body } => {
            let child = analyze_fn(params, body);
            for cap in &child.captures {
                if !is_declared(scopes, cap) {
                    record_capture(captures, cap);
                }
            }
        }
        _ => {}
    }
}

/// Compute the ordered capture list for a function body.
/// `params` are the formal parameters (already excluded).
fn analyze_fn(params: &[String], body: &[Stmt]) -> FnCaptures {
    let mut scopes: Vec<ScopeSet> = vec![params.iter().cloned().collect()];
    let mut captures: Vec<String> = Vec::new();
    analyze_stmts(body, &mut scopes, &mut captures);
    FnCaptures { captures }
}

use crate::assembler::{ByteCodeBuilder, ModuleBuilder};
use crate::module::{Constant, ExceptionEntry, ExceptionTable};
use crate::vm::OpCode;

/// Name of the synthesized module-level (top-level code) function.
/// It always occupies function index 0 of the compiled module.
const MODULE_INIT: &str = "__init__@0";

struct CodeGen<'a> {
    mb: &'a mut ModuleBuilder,
    label_counter: usize,
    fn_captures: std::collections::HashMap<String, FnCaptures>,
    /// Current enclosing-function path (outermost first), e.g. ["sqrt"] while
    /// compiling module-level fn `sqrt`, ["sqrt","inner"] inside its nested
    /// `inner`. Empty while generating the module-level (`__init__@0`) code.
    scope_path: Vec<String>,
    /// True only while generating the module-level (top-level) statements of
    /// `__init__@0`. Module-level `fn`/`export fn` declarations get plain names;
    /// lambdas/nested fns inside module-level code get the `__init__@0$` prefix.
    module_level: bool,
    // per-function state
    bc: ByteCodeBuilder,
    in_main: bool,
    /// Whether we are inside an async function body.
    in_async_fn: bool,
    /// (position in bytecode where u32 offset lives, label name)
    patches: Vec<(usize, String)>,
    /// label name -> bytecode offset
    labels: std::collections::HashMap<String, u32>,
    /// Exception table entries built during compilation of the current function.
    exn_entries: Vec<ExceptionEntry>,
    /// Current try-nesting depth inside the current function.
    try_depth: u32,
}

impl<'a> CodeGen<'a> {
    fn new(mb: &'a mut ModuleBuilder) -> Self {
        CodeGen {
            mb,
            label_counter: 0,
            fn_captures: std::collections::HashMap::new(),
            scope_path: Vec::new(),
            module_level: false,
            bc: ByteCodeBuilder::new(),
            in_main: false,
            in_async_fn: false,
            patches: Vec::new(),
            labels: std::collections::HashMap::new(),
            exn_entries: Vec::new(),
            try_depth: 0,
        }
    }

    /// Fully-qualified name of a function nested in the *current* function body.
    /// - inside module-level code: prefixed with the `__init__@0` container;
    /// - inside a regular function: the enclosing chain joined with `$`, plus
    ///   the function's own name.
    fn full_fn_name(&self, name: &str) -> String {
        if self.module_level {
            format!("{}${}", MODULE_INIT, name)
        } else {
            let mut parts = self.scope_path.clone();
            parts.push(name.to_string());
            parts.join("$")
        }
    }

    // ---- helpers ----

    fn new_label(&mut self, prefix: &str) -> String {
        let label = format!("__{}{}", prefix, self.label_counter);
        self.label_counter += 1;
        label
    }

    fn emit_label(&mut self, name: &str) {
        self.labels.insert(name.to_string(), self.bc.len() as u32);
    }

    /// Emit CONST opcode: add constant to pool, emit its index. Returns the pool index.
    fn emit_const(&mut self, c: Constant) -> usize {
        let idx = self.mb.add_constant(c);
        self.bc.const_idx(idx as u32);
        idx
    }

    fn emit_jmp(&mut self, label: &str) {
        if let Some(&offset) = self.labels.get(label) {
            self.bc.jmp(offset);
        } else {
            let pos = self.bc.len() + 1; // +1: after the JMP opcode byte
            self.patches.push((pos, label.to_string()));
            self.bc.jmp(0); // placeholder
        }
    }

    fn emit_jz(&mut self, label: &str) {
        if let Some(&offset) = self.labels.get(label) {
            self.bc.jz(offset);
        } else {
            let pos = self.bc.len() + 1; // +1: after the JZ opcode byte
            self.patches.push((pos, label.to_string()));
            self.bc.jz(0); // placeholder
        }
    }

    fn resolve_patches(&mut self) -> Result<(), String> {
        for (pos, label) in std::mem::take(&mut self.patches) {
            let offset = *self.labels.get(&label)
                .ok_or_else(|| format!("Undefined label '{}'", label))?;
            self.bc.code[pos..pos + 4].copy_from_slice(&offset.to_le_bytes());
        }
        Ok(())
    }

    fn reset_for_function(&mut self, is_main: bool) {
        self.bc = ByteCodeBuilder::new();
        self.in_main = is_main;
        self.in_async_fn = false;
        self.patches.clear();
        self.labels.clear();
        self.exn_entries.clear();
        self.try_depth = 0;
    }

    /// Walk an AST slice and collect all nested `FnDecl` nodes.
    /// Returns `(local_name, params, body)` — the local name is just the
    /// function's own identifier without scope prefix.
    fn collect_fns<'b>(stmts: &'b [Stmt]) -> Vec<(&'b str, &'b [String], &'b [Stmt])> {
        let mut out = Vec::new();
        for stmt in stmts {
            match stmt {
                Stmt::FnDecl { name, params, body, .. } => {
                    out.push((name.as_str(), params.as_slice(), body.as_slice()));
                    out.extend(Self::collect_fns(body));
                }
                Stmt::Export { name, params, body, .. } => {
                    out.push((name.as_str(), params.as_slice(), body.as_slice()));
                    out.extend(Self::collect_fns(body));
                }
                _ => {}
            }
        }
        out
    }

    /// Collect every `FnDecl` / `Export` with its fully-qualified name.
    ///
    /// A function declared directly at module level gets its plain name
    /// (`sqrt`); a function nested inside a function body is named by joining
    /// the enclosing chain with `$` (e.g. `sqrt$inner`, `a$b$c`).
    fn collect_fns_scoped<'b>(
        stmts: &'b [Stmt],
    ) -> Vec<(String, &'b [String], &'b [Stmt], bool)> {
        fn walk<'b>(
            stmts: &'b [Stmt],
            parent: Option<&str>,
            out: &mut Vec<(String, &'b [String], &'b [Stmt], bool)>,
        ) {
            for stmt in stmts {
                let (name, params, body, is_async) = match stmt {
                    Stmt::FnDecl { name, params, body, is_async, .. } => {
                        (name, params, body, *is_async)
                    }
                    Stmt::Export { name, params, body, .. } => (name, params, body, false),
                    _ => continue,
                };
                let full_name = match parent {
                    Some(p) => format!("{p}${name}"),
                    None => name.clone(),
                };
                out.push((full_name.clone(), params, body, is_async));
                walk(body, Some(&full_name), out);
            }
        }
        let mut out = Vec::new();
        walk(stmts, None, &mut out);
        out
    }

    fn generate(&mut self, program: &[Stmt]) -> Result<(), String> {
        // 1. Collect ALL function declarations with their canonical names.
        let all_fns_scoped = Self::collect_fns_scoped(program);

        // 2. Compute capture analysis (keyed by full name).
        let mut analyses: std::collections::HashMap<String, FnCaptures> = all_fns_scoped
            .iter()
            .map(|(scoped_name, params, body, _is_async)| {
                (scoped_name.clone(), analyze_fn(params, body))
            })
            .collect();
        self.fn_captures = analyses.clone();

        // 3. Pre-register the module-level init function FIRST (it must always
        //    live at index 0), then every user function.
        self.mb.add_function(MODULE_INIT, 0);
        for (scoped_name, _params, _body, is_async) in &all_fns_scoped {
            let a = analyses
                .get(scoped_name.as_str())
                .map(|a| a.captures.len() as u32)
                .unwrap_or(0);
            let idx = self.mb.get_or_add_function(scoped_name, a);
            if *is_async {
                self.mb.set_function_flags(idx, crate::module::FUNC_ASYNC);
            }
        }

        // 4. Compile the module-level code into `__init__@0`.
        self.scope_path = Vec::new();
        self.module_level = true;
        self.reset_for_function(true);
        let mut init_scope = Scope::new();

        for stmt in program {
            self.gen_stmt(stmt, &mut init_scope)?;
        }

        let halted = self.bc.code.last().map_or(false, |&b| {
            b == OpCode::HALT as u8 || b == OpCode::RET as u8
        });
        if !halted {
            self.bc.halt(0);
        }

        self.resolve_patches()?;
        let init_idx = *self.mb.func_name_to_idx.get(MODULE_INIT).unwrap();
        let exn_table = ExceptionTable { entries: std::mem::take(&mut self.exn_entries) };
        self.mb.finish_function_with_lines(
            init_idx,
            std::mem::take(&mut self.bc.code),
            exn_table,
            std::mem::take(&mut self.bc.line_entries),
        );
        self.module_level = false;

        // 5. Compile each user function
        for (scoped_name, params, body, is_async) in &all_fns_scoped {
            let a = analyses
                .remove(scoped_name.as_str())
                .unwrap_or_else(|| FnCaptures { captures: vec![] });
            self.compile_fn_def(scoped_name, params, body, &a, *is_async)?;
        }
        // in_async_fn already reset by next reset_for_function call

        Ok(())
    }

    fn compile_fn_def(
        &mut self, scoped_name: &str, params: &[String], body: &[Stmt], a: &FnCaptures,
        is_async: bool,
    ) -> Result<(), String> {
        // Set the scope path from the fully-qualified name so that nested
        // functions compile with the right `$`-joined chain.
        let saved_path = self.scope_path.clone();
        let saved_module_level = self.module_level;
        self.scope_path = scoped_name.split('$').map(|s| s.to_string()).collect();
        self.module_level = false;

        self.reset_for_function(false);
        self.in_async_fn = is_async;

        let mut fs = Scope::with_params(params);
        fs.captures = a.captures.clone();
        self.gen_stmts_slice(body, &mut fs)?;

        let terminated = self.bc.code.last().map_or(false, |&b| {
            b == OpCode::RET as u8 || b == OpCode::HALT as u8
        });
        if !terminated {
            self.emit_const(Constant::Null);
            self.bc.ret();
        }
        self.resolve_patches()?;

        let idx = *self.mb.func_name_to_idx.get(scoped_name).unwrap();
        let exn_table = ExceptionTable { entries: std::mem::take(&mut self.exn_entries) };
        self.mb.finish_function_with_lines(
            idx,
            std::mem::take(&mut self.bc.code),
            exn_table,
            std::mem::take(&mut self.bc.line_entries),
        );

        // Restore scope path
        self.scope_path = saved_path;
        self.module_level = saved_module_level;
        Ok(())
    }

    // ---- Statement emission ----

    fn gen_stmts_slice(&mut self, stmts: &[Stmt], scope: &mut Scope) -> Result<(), String> {
        let refs: Vec<&Stmt> = stmts.iter().collect();
        self.gen_stmts(&refs, scope)
    }

    fn gen_stmts(&mut self, stmts: &[&Stmt], mut scope: &mut Scope) -> Result<(), String> {
        for stmt in stmts {
            self.gen_stmt(stmt, scope)?;
        }
        Ok(())
    }

    fn gen_stmt(&mut self, stmt: &Stmt, scope: &mut Scope) -> Result<(), String> {
        // Extract source line for debugging
        let stmt_line = match stmt {
            Stmt::Let { line, .. } => *line,
            Stmt::Const { line, .. } => *line,
            Stmt::Assign { line, .. } => *line,
            Stmt::FieldAssign { line, .. } => *line,
            Stmt::IndexAssign { line, .. } => *line,
            Stmt::If { line, .. } => *line,
            Stmt::For { line, .. } => *line,
            Stmt::Return { line, .. } => *line,
            Stmt::Break { line } => *line,
            Stmt::Continue { line } => *line,
            Stmt::ExprStmt { line, .. } => *line,
            Stmt::FnDecl { line, .. } => *line,
            Stmt::Import { line, .. } => *line,
            Stmt::ImportModule { line, .. } => *line,
            Stmt::Export { line, .. } => *line,
            Stmt::Try { line, .. } => *line,
            Stmt::Throw { line, .. } => *line,
            Stmt::Yield { line } => *line,
        };
        self.bc.mark_line(stmt_line as u32);
        match stmt {
            Stmt::Let { name, value, .. } => {
                self.gen_expr(value, scope)?;
                let slot = scope.declare(name, false)? as u32;
                self.bc.store(slot);
            }
            Stmt::Const { name, value, .. } => {
                self.gen_expr(value, scope)?;
                let slot = scope.declare(name, true)? as u32;
                self.bc.store(slot);
            }
            Stmt::Assign { name, value, .. } => {
                let vr = scope.lookup(name)
                    .ok_or_else(|| format!("Undefined variable '{}'", name))?;
                if scope.is_const(name) {
                    return Err(format!("Cannot reassign const variable '{}'", name));
                }
                self.gen_expr(value, scope)?;
                match vr {
                    VarRef::Local(slot) => self.bc.store(slot as u32),
                    VarRef::Upvalue(idx) => self.bc.store_upvalue(idx as u32),
                }
            }
            Stmt::FieldAssign { object, field, value, .. } => {
                self.gen_expr(object, scope)?;
                self.emit_const(Constant::String(field.clone()));
                self.gen_expr(value, scope)?;
                self.bc.set_attr();
            }
            Stmt::IndexAssign { object, index, value, .. } => {
                // Runtime dispatch: array or object?
                self.gen_expr(object, scope)?;
                self.bc.dup();
                self.bc.is_obj();
                let arr_label = self.new_label("idx_set_arr_");
                let merge_label = self.new_label("idx_set_merge_");
                self.emit_jz(&arr_label);

                // Object path: TOSTR index, SET_ATTR
                self.gen_expr(index, scope)?;
                self.bc.tostr();
                self.gen_expr(value, scope)?;
                self.bc.set_attr();
                self.emit_jmp(&merge_label);

                // Array path: integer index, ARRAY_SET
                self.emit_label(&arr_label);
                self.gen_expr(index, scope)?;
                self.gen_expr(value, scope)?;
                self.bc.array_set();

                self.emit_label(&merge_label);
            }
            Stmt::If { condition, then_block, else_if_blocks, else_block, .. } => {
                let end_label = self.new_label("if_end_");
                let mut next_label = self.new_label("if_elif_");

                self.gen_expr(condition, scope)?;
                self.emit_jz(&next_label);
                scope.push();
                self.gen_stmts_slice(then_block, scope)?;
                scope.pop();
                self.emit_jmp(&end_label);

                for (cond, block) in else_if_blocks {
                    self.emit_label(&next_label);
                    next_label = self.new_label("if_elif_");
                    self.gen_expr(cond, scope)?;
                    self.emit_jz(&next_label);
                    scope.push();
                    self.gen_stmts_slice(block, scope)?;
                    scope.pop();
                    self.emit_jmp(&end_label);
                }
                self.emit_label(&next_label);
                if let Some(block) = else_block {
                    scope.push();
                    self.gen_stmts_slice(block, scope)?;
                    scope.pop();
                }
                self.emit_label(&end_label);
            }
            Stmt::For { var, var2, start, end, is_range, body, .. } => {
                let start_label = self.new_label("loop_start_");
                let cont_label = self.new_label("loop_cont_");
                let end_label = self.new_label("loop_end_");

                scope.push();
                scope.loop_stack.push((cont_label.clone(), end_label.clone()));

                if var.is_empty() {
                    // Infinite loop: `for { ... }`
                    self.emit_label(&start_label);
                    self.gen_stmts_slice(body, scope)?;
                    self.emit_label(&cont_label);
                    self.emit_jmp(&start_label);
                } else if *is_range {
                    // Range loop: `for VAR in START..END { ... }`
                    let slot = scope.declare(&var, false)? as u32;
                    self.gen_expr(start, scope)?;
                    self.bc.store(slot);

                    self.emit_label(&start_label);
                    if let Some(end_expr) = end {
                        self.bc.load(slot);
                        self.gen_expr(end_expr, scope)?;
                        self.bc.lt();
                        self.emit_jz(&end_label);
                    }
                    self.gen_stmts_slice(body, scope)?;
                    self.emit_label(&cont_label);
                    self.bc.load(slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(slot);
                    self.emit_jmp(&start_label);
                } else if let Some(val_var) = var2 {
                    // Object iteration: `for k, v in expr { ... }`
                    let obj_slot = scope.declare("__obj", false)? as u32;
                    let keys_slot = scope.declare("__keys", false)? as u32;
                    let len_slot = scope.declare("__len", false)? as u32;
                    let i_slot = scope.declare("__i", false)? as u32;
                    let key_slot = scope.declare(&var, false)? as u32;
                    let val_slot = scope.declare(&val_var, false)? as u32;

                    self.gen_expr(start, scope)?;
                    self.bc.store(obj_slot);
                    self.bc.load(obj_slot);
                    self.bc.object_keys();
                    self.bc.store(keys_slot);
                    self.bc.load(keys_slot);
                    self.bc.array_len();
                    self.bc.store(len_slot);
                    self.emit_const(Constant::Integer(0));
                    self.bc.store(i_slot);

                    self.emit_label(&start_label);
                    self.bc.load(i_slot);
                    self.bc.load(len_slot);
                    self.bc.lt();
                    self.emit_jz(&end_label);

                    self.bc.load(keys_slot);
                    self.bc.load(i_slot);
                    self.bc.array_get();
                    self.bc.store(key_slot);
                    self.bc.load(obj_slot);
                    self.bc.load(key_slot);
                    self.bc.get_attr();
                    self.bc.store(val_slot);

                    self.gen_stmts_slice(body, scope)?;
                    self.emit_label(&cont_label);
                    self.bc.load(i_slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot);
                    self.emit_jmp(&start_label);
                } else {
                    // Single-var iteration: for e in expr { ... }
                    // Runtime dispatch: array or object?
                    // Declare loop variable once for both paths.
                    let elem_slot = scope.declare(&var, false)? as u32;

                    self.gen_expr(start, scope)?;
                    self.bc.dup();
                    self.bc.is_obj();
                    let arr_path = self.new_label("for_arr_");
                    let merge_label = self.new_label("for_merge_");
                    self.emit_jz(&arr_path);

                    // == Object path: iterate keys ==
                    let obj_slot = scope.declare_temp()? as u32;
                    self.bc.store(obj_slot);
                    let keys_slot = scope.declare_temp()? as u32;
                    self.bc.load(obj_slot);
                    self.bc.object_keys();
                    self.bc.store(keys_slot);
                    self.bc.load(keys_slot);
                    self.bc.array_len();
                    let len_slot = scope.declare_temp()? as u32;
                    self.bc.store(len_slot);
                    self.emit_const(Constant::Integer(0));
                    let i_slot = scope.declare_temp()? as u32;
                    self.bc.store(i_slot);

                    let obj_start = self.new_label("for_obj_start_");
                    let obj_cont = self.new_label("for_obj_cont_");
                    let obj_end = self.new_label("for_obj_end_");

                    scope.loop_stack.push((obj_cont.clone(), obj_end.clone()));

                    self.emit_label(&obj_start);
                    self.bc.load(i_slot);
                    self.bc.load(len_slot);
                    self.bc.lt();
                    self.emit_jz(&obj_end);

                    self.bc.load(keys_slot);
                    self.bc.load(i_slot);
                    self.bc.array_get();
                    self.bc.store(elem_slot);

                    self.gen_stmts_slice(body, scope)?;
                    self.emit_label(&obj_cont);
                    self.bc.load(i_slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot);
                    self.emit_jmp(&obj_start);

                    self.emit_label(&obj_end);
                    scope.loop_stack.pop();
                    self.emit_jmp(&merge_label);

                    // == Array path ==
                    self.emit_label(&arr_path);
                    let arr_slot = scope.declare_temp()? as u32;
                    self.bc.store(arr_slot);
                    self.bc.load(arr_slot);
                    self.bc.array_len();
                    let len_slot2 = scope.declare_temp()? as u32;
                    self.bc.store(len_slot2);
                    self.emit_const(Constant::Integer(0));
                    let i_slot2 = scope.declare_temp()? as u32;
                    self.bc.store(i_slot2);

                    let arr_start = self.new_label("for_arr_start_");
                    let arr_cont = self.new_label("for_arr_cont_");
                    let arr_end = self.new_label("for_arr_end_");

                    scope.loop_stack.push((arr_cont.clone(), arr_end.clone()));

                    self.emit_label(&arr_start);
                    self.bc.load(i_slot2);
                    self.bc.load(len_slot2);
                    self.bc.lt();
                    self.emit_jz(&arr_end);

                    self.bc.load(arr_slot);
                    self.bc.load(i_slot2);
                    self.bc.array_get();
                    self.bc.store(elem_slot);

                    self.gen_stmts_slice(body, scope)?;
                    self.emit_label(&arr_cont);
                    self.bc.load(i_slot2);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot2);
                    self.emit_jmp(&arr_start);

                    self.emit_label(&arr_end);
                    scope.loop_stack.pop();
                    self.emit_label(&merge_label);
                }
                self.emit_label(&end_label);

                scope.loop_stack.pop();
                scope.pop();
            }
            Stmt::Return { value: expr, .. } => {
                if self.in_main {
                    match expr {
                        Some(Expr::IntLit(n)) if *n >= 0 && *n <= 255 => {
                            self.bc.halt(*n as u8);
                        }
                        Some(e) => {
                            self.gen_expr(e, scope)?;
                            // Use RET for non-literal main returns — the VM
                            // will halt on RET from the entry frame.
                            self.bc.ret();
                        }
                        None => {
                            self.bc.halt(0);
                        }
                    }
                } else {
                    match expr {
                        Some(e) => { self.gen_expr(e, scope)?; }
                        None => { self.emit_const(Constant::Null); }
                    }
                    self.bc.ret();
                }
            }
            Stmt::Break { .. } => {
                let label = scope.loop_stack.last()
                    .ok_or_else(|| "'break' outside of loop".to_string())?
                    .1.clone();
                self.emit_jmp(&label);
            }
            Stmt::Continue { .. } => {
                let label = scope.loop_stack.last()
                    .ok_or_else(|| "'continue' outside of loop".to_string())?
                    .0.clone();
                self.emit_jmp(&label);
            }
            Stmt::ExprStmt { expr, .. } => {
                self.gen_expr(expr, scope)?;
                self.bc.pop();
            }
            Stmt::FnDecl { name, params: _, body: _, .. } => {
                let slot = scope.declare(name, true)? as u32;
                // Module-level declarations keep their plain name; nested
                // functions get the enclosing `$`-chain prefix.
                let scoped_fn = if self.module_level {
                    name.clone()
                } else {
                    self.full_fn_name(name)
                };
                let child_a = self.fn_captures.get(&scoped_fn).cloned()
                    .unwrap_or_else(|| FnCaptures { captures: vec![] });
                let fn_idx = self.mb.get_or_add_function(&scoped_fn, child_a.captures.len() as u32);
                let fn_pool_idx = self.mb.add_constant(Constant::Function(fn_idx as u32)) as u32;

                let mut descriptors: Vec<(bool, u32)> = Vec::new();
                for cap_name in &child_a.captures {
                    match scope.lookup(cap_name) {
                        Some(VarRef::Local(s)) => descriptors.push((true, s as u32)),
                        Some(VarRef::Upvalue(uv)) => descriptors.push((false, uv as u32)),
                        None => return Err(format!(
                            "Captured variable '{}' not found in scope of '{}'",
                            cap_name, name
                        )),
                    }
                }
                self.bc.closure(fn_pool_idx, &descriptors);
                self.bc.store(slot);
            }
            Stmt::Export { name, params: _, body: _, .. } => {
                let slot = scope.declare(name, true)? as u32;
                // Module-level exports keep their plain name.
                let scoped_fn = if self.module_level {
                    name.clone()
                } else {
                    self.full_fn_name(name)
                };
                let child_a = self.fn_captures.get(&scoped_fn).cloned()
                    .unwrap_or_else(|| FnCaptures { captures: vec![] });
                let fn_idx = self.mb.get_or_add_function(&scoped_fn, child_a.captures.len() as u32);
                // Mark as exported
                self.mb.module.functions[fn_idx].flags |= crate::module::FUNC_EXPORTED;
                let fn_pool_idx = self.mb.add_constant(Constant::Function(fn_idx as u32)) as u32;

                let mut descriptors: Vec<(bool, u32)> = Vec::new();
                for cap_name in &child_a.captures {
                    match scope.lookup(cap_name) {
                        Some(VarRef::Local(s)) => descriptors.push((true, s as u32)),
                        Some(VarRef::Upvalue(uv)) => descriptors.push((false, uv as u32)),
                        None => return Err(format!(
                            "Captured variable '{}' not found in scope of '{}'",
                            cap_name, name
                        )),
                    }
                }
                self.bc.closure(fn_pool_idx, &descriptors);
                self.bc.store(slot);
            }
            Stmt::Import { names, module, .. } => {
                // Generate code to load the module and extract each imported name.
                let module_name_idx = self.mb.add_constant(
                    Constant::String(module.clone())) as u32;
                self.bc.load_module(module_name_idx);
                // For each imported name, extract from the module via GET_ATTR.
                for name in names {
                    self.bc.dup();
                    self.emit_const(Constant::String(name.clone()));
                    self.bc.get_attr();
                    let slot = scope.declare(name, true)? as u32;
                    self.bc.store(slot);
                }
                self.bc.pop(); // pop the ModuleRef
            }
            Stmt::ImportModule { path, alias, .. } => {
                // import "path" as alias → LOAD_MODULE, store ModuleRef as local.
                let module_name_idx = self.mb.add_constant(
                    Constant::String(path.clone())) as u32;
                self.bc.load_module(module_name_idx);
                let slot = scope.declare(&alias, true)? as u32;
                self.bc.store(slot);
            }
            Stmt::Try { try_block, catch_block, finally_block, .. } => {
                let after_label = self.new_label("try_after_");
                let catch_label = if catch_block.is_some() { Some(self.new_label("try_catch_")) } else { None };
                let finally_label = if finally_block.is_some() { Some(self.new_label("try_finally_")) } else { None };

                let has_catch = catch_block.is_some();
                let has_finally = finally_block.is_some();
                let depth = self.try_depth;
                self.try_depth += 1;

                if has_catch && has_finally {
                    let (var_name, catch_body) = catch_block.as_ref().unwrap();
                    let finally_body = finally_block.as_ref().unwrap();
                    let outer_start = self.bc.len() as u32;
                    let outer_depth = depth;
                    self.try_depth += 1;

                    let inner_start = self.bc.len() as u32;
                    let inner_depth = outer_depth + 1;

                    scope.push();
                    self.gen_stmts_slice(try_block, scope)?;
                    scope.pop();

                    let inner_end = self.bc.len() as u32;
                    if let Some(ref fl) = finally_label { self.emit_jmp(fl); }

                    if let Some(ref cl) = catch_label {
                        self.emit_label(cl);
                        let slot = scope.declare(var_name, false)? as u32;
                        self.bc.store(slot);
                        scope.push();
                        self.gen_stmts_slice(catch_body, scope)?;
                        scope.pop();
                        if let Some(ref fl) = finally_label { self.emit_jmp(fl); }
                    }

                    let outer_end = self.bc.len() as u32;

                    // Emit the finally label NOW so the outer entry can reference it.
                    if let Some(ref fl) = finally_label {
                        self.emit_label(fl);
                    }

                    self.exn_entries.push(ExceptionEntry {
                        start_ip: inner_start, end_ip: inner_end,
                        catch_ip: catch_label.as_ref().and_then(|l| self.labels.get(l).copied()),
                        finally_ip: None, depth: inner_depth,
                    });
                    self.exn_entries.push(ExceptionEntry {
                        start_ip: outer_start, end_ip: outer_end,
                        catch_ip: None,
                        finally_ip: finally_label.as_ref().and_then(|l| self.labels.get(l).copied()),
                        depth: outer_depth,
                    });

                    if let Some(finally_body) = finally_block {
                        scope.push();
                        self.gen_stmts_slice(finally_body, scope)?;
                        scope.pop();
                        let pos = self.bc.len() + 1;
                        self.patches.push((pos, after_label.clone()));
                        self.bc.exit_finally(0);
                    }
                    self.emit_label(&after_label);
                    self.try_depth -= 1;
                } else {
                    let start_ip = self.bc.len() as u32;

                    scope.push();
                    self.gen_stmts_slice(try_block, scope)?;
                    scope.pop();

                    let end_ip = self.bc.len() as u32;

                    if let Some(ref fl) = finally_label { self.emit_jmp(fl); }
                    else if catch_label.is_some() { self.emit_jmp(&after_label); }

                    if catch_label.is_some() {
                        let cl = catch_label.as_ref().unwrap();
                        let (var_name, catch_body) = catch_block.as_ref().unwrap();
                        self.emit_label(cl);
                        let slot = scope.declare(var_name, false)? as u32;
                        self.bc.store(slot);
                        scope.push();
                        self.gen_stmts_slice(catch_body, scope)?;
                        scope.pop();
                        if let Some(ref fl) = finally_label { self.emit_jmp(fl); }
                    }

                    if finally_label.is_some() {
                        let fl = finally_label.as_ref().unwrap();
                        let finally_body = finally_block.as_ref().unwrap();
                        self.emit_label(fl);
                        scope.push();
                        self.gen_stmts_slice(finally_body, scope)?;
                        scope.pop();
                        let pos = self.bc.len() + 1;
                        self.patches.push((pos, after_label.clone()));
                        self.bc.exit_finally(0);
                    }
                    self.emit_label(&after_label);

                    self.exn_entries.push(ExceptionEntry {
                        start_ip, end_ip,
                        catch_ip: catch_label.as_ref().and_then(|l| self.labels.get(l).copied()),
                        finally_ip: if catch_label.is_none() {
                            finally_label.as_ref().and_then(|l| self.labels.get(l).copied())
                        } else { None },
                        depth,
                    });
                }

                self.try_depth -= 1;
            }
            Stmt::Yield { .. } => {
                if !self.in_async_fn {
                    return Err("'yield' can only be used inside an async function".to_string());
                }
                self.bc.yield_();
            }
            Stmt::Throw { expr, .. } => {
                self.gen_expr(expr, scope)?;
                self.bc.throw();
            }
        }
        Ok(())
    }

    // ---- Expression emission ----

    fn gen_expr(&mut self, expr: &Expr, scope: &mut Scope) -> Result<(), String> {
        match expr {
            Expr::IntLit(n) => { self.emit_const(Constant::Integer(*n)); }
            Expr::FloatLit(f) => { self.emit_const(Constant::Float(*f)); }
            Expr::StringLit(s) => { self.emit_const(Constant::String(s.clone())); }
            Expr::CharLit(c) => { self.emit_const(Constant::Integer(*c as i64)); }
            Expr::NullLit => { self.emit_const(Constant::Null); }
            Expr::BoolLit(b) => { self.emit_const(Constant::Bool(*b)); }
            Expr::Ident(name) => {
                let vr = scope.lookup(name);
                match vr {
                    Some(VarRef::Local(slot)) => self.bc.load(slot as u32),
                    Some(VarRef::Upvalue(idx)) => self.bc.load_upvalue(idx as u32),
                    None => {
                        // Native functions are first-class: push a closure over
                        // their stub via CONST (equivalent to CLOSURE with no
                        // upvalues, but doesn't trip the VM's closure-over-native
                        // guard). The stub keeps the native's plain name.
                        if crate::builtin::NATIVE_FUNCTIONS.contains_key(name.as_str()) {
                            let native_name = name.clone();
                            let fn_idx = self.mb.get_or_add_function(&native_name, 0);
                            self.mb.module.functions[fn_idx].flags |= crate::module::FUNC_NATIVE;
                            let fn_pool_idx = self.mb.add_constant(
                                Constant::Function(fn_idx as u32)) as u32;
                            self.bc.const_idx(fn_pool_idx);
                        } else {
                            return Err(format!("Undefined variable '{}'", name));
                        }
                    }
                }
            }
            Expr::Binary { op, left, right } => {
                match op {
                    BinOp::Add => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.add(); }
                    BinOp::Sub => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.sub(); }
                    BinOp::Mul => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.mul(); }
                    BinOp::Div => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.div(); }
                    BinOp::Mod => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.modulo(); }
                    BinOp::Eq => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.eq(); }
                    BinOp::NotEq => {
                        self.gen_expr(left, scope)?; self.gen_expr(right, scope)?;
                        self.bc.eq(); self.emit_const(Constant::Integer(0)); self.bc.eq();
                    }
                    BinOp::Lt => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.lt(); }
                    BinOp::Gt => { self.gen_expr(right, scope)?; self.gen_expr(left, scope)?; self.bc.lt(); }
                    BinOp::GtEq => {
                        self.gen_expr(left, scope)?; self.gen_expr(right, scope)?;
                        self.bc.lt(); self.emit_const(Constant::Integer(0)); self.bc.eq();
                    }
                    BinOp::LtEq => {
                        self.gen_expr(right, scope)?; self.gen_expr(left, scope)?;
                        self.bc.lt(); self.emit_const(Constant::Integer(0)); self.bc.eq();
                    }
                    BinOp::BitAnd => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.bit_and(); }
                    BinOp::BitOr  => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.bit_or(); }
                    BinOp::BitXor => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.bit_xor(); }
                    BinOp::Shl   => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.shl(); }
                    BinOp::Shr   => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.shr(); }
                    BinOp::LogShr => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.bc.lshr(); }
                    BinOp::And   => {
                        // Short-circuit: left && right
                        // If left is falsy, skip right and return left.
                        self.gen_expr(left, scope)?;
                        self.bc.dup();
                        let end_label = self.new_label("sc_and_end_");
                        self.emit_jz(&end_label);
                        self.bc.pop(); // left was truthy, discard it
                        self.gen_expr(right, scope)?;
                        self.emit_label(&end_label);
                    }
                    BinOp::Or    => {
                        // Short-circuit: left || right
                        // If left is truthy, skip right and return left.
                        self.gen_expr(left, scope)?;
                        self.bc.dup();
                        let eval_right = self.new_label("sc_or_right_");
                        let end_label = self.new_label("sc_or_end_");
                        self.emit_jz(&eval_right);   // if falsy → evaluate right
                        // truthy path: stack has [a], keep it and skip right
                        self.emit_jmp(&end_label);
                        self.emit_label(&eval_right);
                        self.bc.pop(); // discard falsy left
                        self.gen_expr(right, scope)?;
                        self.emit_label(&end_label);
                    }
                }
            }
            Expr::Unary { op, operand } => {
                match op {
                    UnOp::Neg => {
                        self.emit_const(Constant::Integer(0));
                        self.gen_expr(operand, scope)?;
                        self.bc.sub();
                    }
                    UnOp::BitNot => {
                        self.gen_expr(operand, scope)?;
                        self.bc.bit_not();
                    }
                    UnOp::Not => {
                        self.gen_expr(operand, scope)?;
                        self.emit_const(Constant::Integer(0));
                        self.bc.eq();
                    }
                }
            }
            Expr::Ternary { condition, then_branch, else_branch } => {
                let else_label = self.new_label("tern_else_");
                let end_label = self.new_label("tern_end_");
                self.gen_expr(condition, scope)?;
                self.emit_jz(&else_label);
                self.gen_expr(then_branch, scope)?;
                self.emit_jmp(&end_label);
                self.emit_label(&else_label);
                self.gen_expr(else_branch, scope)?;
                self.emit_label(&end_label);
            }
            Expr::Call { callee, args } => {
                // If callee is a simple Ident, use the existing name-resolution path.
                if let Expr::Ident(name) = callee.as_ref() {
                    for arg in args {
                        self.gen_expr(arg, scope)?;
                    }
                    match scope.lookup(name) {
                        Some(VarRef::Local(slot)) => {
                            self.bc.load(slot as u32);
                            self.bc.call(args.len() as u32);
                        }
                        Some(VarRef::Upvalue(idx)) => {
                            self.bc.load_upvalue(idx as u32);
                            self.bc.call(args.len() as u32);
                        }
                        None => {
                            let mut found = false;
                            for depth in (0..=self.scope_path.len()).rev() {
                                let prefix: String = self.scope_path[..depth].join("$");
                                let candidate = if prefix.is_empty() {
                                    name.clone()
                                } else {
                                    format!("{}${}", prefix, name)
                                };
                                if let Some(&fn_idx) = self.mb.func_name_to_idx.get(&candidate) {
                                    let pool_idx = self.mb.add_constant(
                                        Constant::Function(fn_idx as u32)) as u32;
                                    self.bc.const_idx(pool_idx);
                                    self.bc.call(args.len() as u32);
                                    found = true;
                                    break;
                                }
                            }
                            if !found {
                                if crate::builtin::NATIVE_FUNCTIONS.contains_key(name.as_str()) {
                                    // Register the native stub under its plain name
                                    // (no __native_ prefix).
                                    let native_name = name.clone();
                                    let fn_idx = self.mb.get_or_add_function(&native_name, 0);
                                    self.mb.module.functions[fn_idx].flags |= crate::module::FUNC_NATIVE;
                                    let pool_idx = self.mb.add_constant(
                                        Constant::Function(fn_idx as u32)) as u32;
                                    self.bc.const_idx(pool_idx);
                                    self.bc.call(args.len() as u32);
                                    found = true;
                                }
                            }
                            if !found {
                                return Err(format!("Undefined function '{}'", name));
                            }
                        }
                    }
                } else {
                    // General case: evaluate arguments first, then callee, then CALL.
                    for arg in args {
                        self.gen_expr(arg, scope)?;
                    }
                    self.gen_expr(callee, scope)?;
                    self.bc.call(args.len() as u32);
                }
            }
            Expr::Await(expr) => {
                self.gen_expr(expr, scope)?;
                self.bc.await_();
            }
            Expr::ObjectLit(fields) => {
                self.bc.new_obj();
                for (key, value) in fields {
                    self.bc.dup();
                    self.emit_const(Constant::String(key.clone()));
                    self.gen_expr(value, scope)?;
                    self.bc.set_attr();
                }
            }
            Expr::ArrayLit(elems) => {
                for elem in elems {
                    self.gen_expr(elem, scope)?;
                }
                self.bc.new_array(elems.len() as u32);
            }
            Expr::ListComp { expr, var, var2, iterable, condition, is_range, end } => {
                scope.push();
                self.bc.new_array(0);
                let result_slot = scope.declare_temp()? as u32;
                self.bc.store(result_slot);

                if *is_range {
                    // --- Range: [expr for var in start..end] ---
                    let slot = scope.declare(&var, false)? as u32;
                    self.gen_expr(iterable, scope)?;
                    self.bc.store(slot);

                    let loop_label = self.new_label("lc_range_loop_");
                    let end_label = self.new_label("lc_range_end_");
                    let skip_label = if condition.is_some() { Some(self.new_label("lc_skip_")) } else { None };

                    self.emit_label(&loop_label);
                    if let Some(end_expr) = end {
                        self.bc.load(slot);
                        self.gen_expr(end_expr, scope)?;
                        self.bc.lt();
                        self.emit_jz(&end_label);
                    }

                    if let Some(cond) = condition {
                        self.gen_expr(cond, scope)?;
                        self.emit_jz(&skip_label.clone().unwrap());
                    }

                    self.bc.load(result_slot);
                    self.gen_expr(expr, scope)?;
                    self.bc.array_push();
                    self.bc.store(result_slot);

                    if let Some(ref label) = skip_label {
                        self.emit_label(label);
                    }

                    self.bc.load(slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(slot);
                    self.emit_jmp(&loop_label);

                    self.emit_label(&end_label);
                } else if let Some(val_var) = var2 {
                    // --- Object iteration: [expr for k, v in obj] ---
                    let obj_slot = scope.declare_temp()? as u32;
                    let keys_slot = scope.declare_temp()? as u32;
                    let len_slot = scope.declare_temp()? as u32;
                    let i_slot = scope.declare_temp()? as u32;
                    let key_slot = scope.declare(&var, false)? as u32;
                    let val_slot = scope.declare(&val_var, false)? as u32;

                    self.gen_expr(iterable, scope)?;
                    self.bc.store(obj_slot);
                    self.bc.load(obj_slot);
                    self.bc.object_keys();
                    self.bc.store(keys_slot);
                    self.bc.load(keys_slot);
                    self.bc.array_len();
                    self.bc.store(len_slot);
                    self.emit_const(Constant::Integer(0));
                    self.bc.store(i_slot);

                    let loop_label = self.new_label("lc_loop_");
                    let end_label = self.new_label("lc_end_");
                    let skip_label = if condition.is_some() { Some(self.new_label("lc_skip_")) } else { None };

                    self.emit_label(&loop_label);
                    self.bc.load(i_slot);
                    self.bc.load(len_slot);
                    self.bc.lt();
                    self.emit_jz(&end_label);

                    // key = keys[i]; value = obj[key]
                    self.bc.load(keys_slot);
                    self.bc.load(i_slot);
                    self.bc.array_get();
                    self.bc.store(key_slot);
                    self.bc.load(obj_slot);
                    self.bc.load(key_slot);
                    self.bc.get_attr();
                    self.bc.store(val_slot);

                    if let Some(cond) = condition {
                        self.gen_expr(cond, scope)?;
                        self.emit_jz(&skip_label.clone().unwrap());
                    }

                    self.bc.load(result_slot);
                    self.gen_expr(expr, scope)?;
                    self.bc.array_push();
                    self.bc.store(result_slot);

                    if let Some(ref label) = skip_label {
                        self.emit_label(label);
                    }

                    self.bc.load(i_slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot);
                    self.emit_jmp(&loop_label);

                    self.emit_label(&end_label);
                } else {
                    // --- Single-var iteration: array or object ---
                    // Runtime dispatch: DUP, IS_OBJ to decide path
                    self.gen_expr(iterable, scope)?;
                    self.bc.dup();
                    self.bc.is_obj();
                    let arr_label = self.new_label("lc_arr_");
                    let merge_label = self.new_label("lc_merge_");

                    self.emit_jz(&arr_label);

                    // Declare loop var once for both paths
                    let var_slot = scope.declare(var, false)? as u32;

                    // == Object path: iterate keys ==
                    let obj_slot = scope.declare_temp()? as u32;
                    self.bc.store(obj_slot);
                    let keys_slot = scope.declare_temp()? as u32;
                    self.bc.load(obj_slot);
                    self.bc.object_keys();
                    self.bc.store(keys_slot);
                    self.bc.load(keys_slot);
                    self.bc.array_len();
                    let len_slot = scope.declare_temp()? as u32;
                    self.bc.store(len_slot);
                    self.emit_const(Constant::Integer(0));
                    let i_slot = scope.declare_temp()? as u32;
                    self.bc.store(i_slot);

                    let loop_label = self.new_label("lc_loop_");
                    let end_label = self.new_label("lc_end_");
                    let skip_label = if condition.is_some() { Some(self.new_label("lc_skip_")) } else { None };

                    self.emit_label(&loop_label);
                    self.bc.load(i_slot);
                    self.bc.load(len_slot);
                    self.bc.lt();
                    self.emit_jz(&end_label);
                    self.bc.load(keys_slot);
                    self.bc.load(i_slot);
                    self.bc.array_get();
                    self.bc.store(var_slot);

                    if let Some(cond) = condition {
                        self.gen_expr(cond, scope)?;
                        self.emit_jz(&skip_label.clone().unwrap());
                    }
                    self.bc.load(result_slot);
                    self.gen_expr(expr, scope)?;
                    self.bc.array_push();
                    self.bc.store(result_slot);
                    if let Some(ref label) = skip_label {
                        self.emit_label(label);
                    }
                    self.bc.load(i_slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot);
                    self.emit_jmp(&loop_label);
                    self.emit_label(&end_label);
                    self.emit_jmp(&merge_label);

                    // == Array path ==
                    self.emit_label(&arr_label);
                    let arr_slot = scope.declare_temp()? as u32;
                    self.bc.store(arr_slot);
                    self.bc.load(arr_slot);
                    self.bc.array_len();
                    let len_slot2 = scope.declare_temp()? as u32;
                    self.bc.store(len_slot2);
                    self.emit_const(Constant::Integer(0));
                    let i_slot2 = scope.declare_temp()? as u32;
                    self.bc.store(i_slot2);

                    let loop_label2 = self.new_label("lc_loop_");
                    let end_label2 = self.new_label("lc_end_");
                    let skip_label2 = if condition.is_some() { Some(self.new_label("lc_skip_")) } else { None };

                    self.emit_label(&loop_label2);
                    self.bc.load(i_slot2);
                    self.bc.load(len_slot2);
                    self.bc.lt();
                    self.emit_jz(&end_label2);
                    self.bc.load(arr_slot);
                    self.bc.load(i_slot2);
                    self.bc.array_get();
                    self.bc.store(var_slot);

                    if let Some(cond) = condition {
                        self.gen_expr(cond, scope)?;
                        self.emit_jz(&skip_label2.clone().unwrap());
                    }
                    self.bc.load(result_slot);
                    self.gen_expr(expr, scope)?;
                    self.bc.array_push();
                    self.bc.store(result_slot);
                    if let Some(ref label) = skip_label2 {
                        self.emit_label(label);
                    }
                    self.bc.load(i_slot2);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot2);
                    self.emit_jmp(&loop_label2);
                    self.emit_label(&end_label2);

                    // Merge
                    self.emit_label(&merge_label);
                }
                // LOAD result
                self.bc.load(result_slot);
                scope.pop();
            }
            Expr::ObjectComp { key, value, var, var2, iterable, condition } => {
                scope.push();
                // Create empty object
                self.bc.new_obj();
                let result_slot = scope.declare_temp()? as u32;
                self.bc.store(result_slot);

                if let Some(val_var) = var2 {
                    // --- Object iteration: {key: val for k, v in obj} ---
                    let obj_slot = scope.declare_temp()? as u32;
                    let keys_slot = scope.declare_temp()? as u32;
                    let len_slot = scope.declare_temp()? as u32;
                    let i_slot = scope.declare_temp()? as u32;
                    let key_slot = scope.declare(&var, false)? as u32;
                    let val_slot = scope.declare(&val_var, false)? as u32;

                    self.gen_expr(iterable, scope)?;
                    self.bc.store(obj_slot);
                    self.bc.load(obj_slot);
                    self.bc.object_keys();
                    self.bc.store(keys_slot);
                    self.bc.load(keys_slot);
                    self.bc.array_len();
                    self.bc.store(len_slot);
                    self.emit_const(Constant::Integer(0));
                    self.bc.store(i_slot);

                    let loop_label = self.new_label("oc_loop_");
                    let end_label = self.new_label("oc_end_");
                    let skip_label = if condition.is_some() { Some(self.new_label("oc_skip_")) } else { None };

                    self.emit_label(&loop_label);
                    self.bc.load(i_slot);
                    self.bc.load(len_slot);
                    self.bc.lt();
                    self.emit_jz(&end_label);

                    // key = keys[i]
                    self.bc.load(keys_slot);
                    self.bc.load(i_slot);
                    self.bc.array_get();
                    self.bc.store(key_slot);
                    // value = obj[key]
                    self.bc.load(obj_slot);
                    self.bc.load(key_slot);
                    self.bc.get_attr();
                    self.bc.store(val_slot);

                    if let Some(cond) = condition {
                        self.gen_expr(cond, scope)?;
                        self.emit_jz(&skip_label.clone().unwrap());
                    }

                    // LOAD result, gen key, TOSTR, gen value, SET_ATTR (modifies in-place)
                    self.bc.load(result_slot);
                    self.gen_expr(key, scope)?;
                    self.bc.tostr();
                    self.gen_expr(value, scope)?;
                    self.bc.set_attr();

                    if let Some(ref label) = skip_label {
                        self.emit_label(label);
                    }

                    self.bc.load(i_slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot);
                    self.emit_jmp(&loop_label);

                    self.emit_label(&end_label);
                } else {
                    // --- Single-var iteration over array or object ---
                    self.gen_expr(iterable, scope)?;
                    self.bc.dup();
                    self.bc.is_obj();
                    let arr_label = self.new_label("oc_arr_");
                    let merge_label = self.new_label("oc_merge_");

                    self.emit_jz(&arr_label);

                    // Declare loop var once for both paths
                    let var_slot = scope.declare(var, false)? as u32;

                    // == Object path: iterate keys ==
                    let obj_slot = scope.declare_temp()? as u32;
                    self.bc.store(obj_slot);
                    let keys_slot = scope.declare_temp()? as u32;
                    self.bc.load(obj_slot);
                    self.bc.object_keys();
                    self.bc.store(keys_slot);
                    self.bc.load(keys_slot);
                    self.bc.array_len();
                    let len_slot = scope.declare_temp()? as u32;
                    self.bc.store(len_slot);
                    self.emit_const(Constant::Integer(0));
                    let i_slot = scope.declare_temp()? as u32;
                    self.bc.store(i_slot);

                    let loop_label = self.new_label("oc_loop_");
                    let end_label = self.new_label("oc_end_");
                    let skip_label = if condition.is_some() { Some(self.new_label("oc_skip_")) } else { None };

                    self.emit_label(&loop_label);
                    self.bc.load(i_slot);
                    self.bc.load(len_slot);
                    self.bc.lt();
                    self.emit_jz(&end_label);
                    self.bc.load(keys_slot);
                    self.bc.load(i_slot);
                    self.bc.array_get();
                    self.bc.store(var_slot);

                    if let Some(cond) = condition {
                        self.gen_expr(cond, scope)?;
                        self.emit_jz(&skip_label.clone().unwrap());
                    }
                    self.bc.load(result_slot);
                    self.gen_expr(key, scope)?;
                    self.bc.tostr();
                    self.gen_expr(value, scope)?;
                    self.bc.set_attr();
                    if let Some(ref label) = skip_label {
                        self.emit_label(label);
                    }
                    self.bc.load(i_slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot);
                    self.emit_jmp(&loop_label);
                    self.emit_label(&end_label);
                    self.emit_jmp(&merge_label);

                    // == Array path ==
                    self.emit_label(&arr_label);
                    let arr_slot = scope.declare_temp()? as u32;
                    self.bc.store(arr_slot);
                    self.bc.load(arr_slot);
                    self.bc.array_len();
                    let len_slot2 = scope.declare_temp()? as u32;
                    self.bc.store(len_slot2);
                    self.emit_const(Constant::Integer(0));
                    let i_slot2 = scope.declare_temp()? as u32;
                    self.bc.store(i_slot2);

                    let loop_label2 = self.new_label("oc_loop_");
                    let end_label2 = self.new_label("oc_end_");
                    let skip_label2 = if condition.is_some() { Some(self.new_label("oc_skip_")) } else { None };

                    self.emit_label(&loop_label2);
                    self.bc.load(i_slot2);
                    self.bc.load(len_slot2);
                    self.bc.lt();
                    self.emit_jz(&end_label2);
                    self.bc.load(arr_slot);
                    self.bc.load(i_slot2);
                    self.bc.array_get();
                    self.bc.store(var_slot);

                    if let Some(cond) = condition {
                        self.gen_expr(cond, scope)?;
                        self.emit_jz(&skip_label2.clone().unwrap());
                    }
                    self.bc.load(result_slot);
                    self.gen_expr(key, scope)?;
                    self.bc.tostr();
                    self.gen_expr(value, scope)?;
                    self.bc.set_attr();
                    if let Some(ref label) = skip_label2 {
                        self.emit_label(label);
                    }
                    self.bc.load(i_slot2);
                    self.emit_const(Constant::Integer(1));
                    self.bc.add();
                    self.bc.store(i_slot2);
                    self.emit_jmp(&loop_label2);
                    self.emit_label(&end_label2);

                    // Merge
                    self.emit_label(&merge_label);
                }
                // LOAD result
                self.bc.load(result_slot);
                scope.pop();
            }
            Expr::Lambda { params, body } => {
                // Compile as an anonymous function and emit a CLOSURE.
                let fn_name = format!("__lambda_{}", self.label_counter);
                self.label_counter += 1;
                let scoped = self.full_fn_name(&fn_name);
                let a = analyze_fn(&params, &body);
                let fn_idx = self.mb.get_or_add_function(&scoped, a.captures.len() as u32);

                // Compile the lambda body
                let saved_path = self.scope_path.clone();
                let saved_module_level = self.module_level;
                self.scope_path = scoped.split('$').map(|s| s.to_string()).collect();
                self.module_level = false;
                let saved_bc = std::mem::replace(&mut self.bc, ByteCodeBuilder::new());
                let saved_patches = std::mem::take(&mut self.patches);
                let saved_labels = std::mem::take(&mut self.labels);
                let saved_exn = std::mem::take(&mut self.exn_entries);
                let saved_depth = self.try_depth;
                let saved_in_main = self.in_main;
                self.try_depth = 0;
                self.in_main = false;

                let mut fs = Scope::with_params(&params);
                fs.captures = a.captures.clone();
                self.gen_stmts_slice(&body, &mut fs)?;
                let terminated = self.bc.code.last().map_or(false, |&b| {
                    b == OpCode::RET as u8 || b == OpCode::HALT as u8
                });
                if !terminated {
                    self.emit_const(Constant::Null);
                    self.bc.ret();
                }
                self.resolve_patches()?;
                let exn_table = ExceptionTable { entries: std::mem::take(&mut self.exn_entries) };
                self.mb.finish_function_with_lines(fn_idx, std::mem::take(&mut self.bc.code), exn_table, std::mem::take(&mut self.bc.line_entries));

                // Restore outer function state
                self.bc = saved_bc;
                self.patches = saved_patches;
                self.labels = saved_labels;
                self.exn_entries = saved_exn;
                self.try_depth = saved_depth;
                self.in_main = saved_in_main;
                self.scope_path = saved_path;
                self.module_level = saved_module_level;

                // Emit CLOSURE instruction
                let fn_pool_idx = self.mb.add_constant(Constant::Function(fn_idx as u32)) as u32;
                let mut descriptors: Vec<(bool, u32)> = Vec::new();
                for cap_name in &a.captures {
                    match scope.lookup(cap_name) {
                        Some(VarRef::Local(s)) => descriptors.push((true, s as u32)),
                        Some(VarRef::Upvalue(uv)) => descriptors.push((false, uv as u32)),
                        None => return Err(format!(
                            "Captured variable '{}' not found in scope of lambda", cap_name
                        )),
                    }
                }
                self.bc.closure(fn_pool_idx, &descriptors);
            }
            Expr::FieldAccess { object, field } => {
                self.gen_expr(object, scope)?;
                self.emit_const(Constant::String(field.clone()));
                self.bc.get_attr();
            }
            Expr::IndexAccess { object, index } => {
                // Runtime dispatch: array or object?
                self.gen_expr(object, scope)?;
                self.bc.dup();
                self.bc.is_obj();
                let arr_label = self.new_label("idx_arr_");
                let merge_label = self.new_label("idx_merge_");
                self.emit_jz(&arr_label);

                // Object path: TOSTR index, GET_ATTR
                self.gen_expr(index, scope)?;
                self.bc.tostr();
                self.bc.get_attr();
                self.emit_jmp(&merge_label);

                // Array path: integer index, ARRAY_GET
                self.emit_label(&arr_label);
                self.gen_expr(index, scope)?;
                self.bc.array_get();

                self.emit_label(&merge_label);
            }
        }
        Ok(())
    }
}


// fn escape_string(s: &str) -> String {
//     let mut r = String::new();
//     for c in s.chars() {
//         match c {
//             '\n' => r.push_str("\\n"),
//             '\r' => r.push_str("\\r"),
//             '\t' => r.push_str("\\t"),
//             '\\' => r.push_str("\\\\"),
//             '"' => r.push_str("\\\""),
//             '\'' => r.push_str("\\'"),
//             c => r.push(c),
//         }
//     }
//     r
// }

// fn escape_char(c: char) -> String {
//     match c {
//         '\n' => "\\n".to_string(),
//         '\r' => "\\r".to_string(),
//         '\t' => "\\t".to_string(),
//         '\\' => "\\\\".to_string(),
//         '\'' => "\\'".to_string(),
//         '"' => "\\\"".to_string(),
//         c => c.to_string(),
//     }
// }

// ===== Public API =====

use crate::module::Module;

/// Parse and compile source to a `Module` using the direct bytecode path.
pub fn compile_to_module(source: &str) -> Result<Module, String> {
    let mut lexer = Lexer::new(source);
    let tokens = lexer.tokenize()?;
    let mut parser = Parser::new(tokens);
    let program = parser.parse_program()?;
    let mut mb = ModuleBuilder::new("main");
    {
        let mut codegen = CodeGen::new(&mut mb);
        codegen.generate(&program)?;
    }
    Ok(mb.finalize())
}

/// Parse and compile source to bytecode `Vec<u8>` using the direct path.
pub fn compile_to_bytes(source: &str) -> Result<Vec<u8>, String> {
    let module = compile_to_module(source)?;
    Ok(module.to_bytes())
}

/// Parse and compile source to text assembly (legacy path).
pub fn compile(path: &str, source: &str) -> Result<String, String> {
    // Use the direct bytecode path then re-serialize via the assembler
    // to produce the text format. This preserves backward compatibility
    // for the `compile` CLI subcommand.
    let module = compile_to_module(source)?;
    let bytes = module.to_bytes();
    // Round-trip through the assembler's module parser to get text.
    // Since we don't have a Module→text printer, we return a placeholder.
    // The `compile` command is kept for backward compat; users who want
    // the old text assembly should use the text-assembler path directly.
    let p = std::path::Path::new(path);

    let mut new_path = p.to_path_buf();
    new_path.set_extension("ybc");
    if let Ok(_) = std::fs::write(&new_path, bytes) {
        return Ok(new_path.to_string_lossy().to_string());
    } 
    Err(format!("Failed to write compiled bytecode to '{}'", new_path.to_string_lossy()))
}

/// Compile a source file to text assembly (legacy).
pub fn compile_file(path: &str) -> Result<String, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read file '{}': {}", path, e))?;
    compile(path, &source)
}

// ===== Tests =====

#[cfg(test)]
mod tests {
    use super::*;

    fn run_script(source: &str) -> Result<i64, String> {
        let bytecode = compile_to_bytes(source)?;
        let mut vm = crate::vm::VM::new(bytecode);
        vm.run()
    }

    #[test]
    fn test_basic_return() {
        assert_eq!(run_script("return 42;").unwrap(), 42);
        assert_eq!(run_script("return 0;").unwrap(), 0);
        assert_eq!(run_script("return;").unwrap(), 0);
    }

    #[test]
    fn test_variables_and_arithmetic() {
        let code = "
            let x = 10;
            let y = 20;
            let z = x + y;
            if z == 30 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_const_reassignment_error() {
        let code = "
            const x = 5;
            x = 10;
        ";
        assert!(run_script(code).is_err());
    }

    #[test]
    fn test_if_else_if_else() {
        let code = "
            let x = 20;
            if x == 10 {
                return 1;
            } else if x == 20 {
                return 2;
            } else {
                return 3;
            }
        ";
        assert_eq!(run_script(code).unwrap(), 2);
    }

    #[test]
    fn test_for_loop() {
        let code = "
            let sum = 0;
            for i in 0..5 {
                sum = sum + i + 1;
            }
            if sum == 15 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_for_break_continue() {
        let code = "
            let sum = 0;
            for i in 0..10 {
                if i == 7 { break; }
                if i < 3 { continue; }
                sum = sum + i;
            }
            if sum == 18 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_function_calls() {
        let code = "
            fn add(a, b) {
                return a + b;
            }
            let result = add(3, 7);
            if result == 10 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_recursion() {
        let code = "
            fn fact(n) {
                if n <= 1 { return 1; }
                return n * fact(n - 1);
            }
            let result = fact(5);
            if result == 120 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_object_literals() {
        let code = r#"
            let user = { name: "Alice", score: 90 };
            user.score = user.score + 10;
            if user.score == 100 { return 42; }
            return 0;
        "#;
        assert_eq!(run_script(code).unwrap(), 42);
    }

    #[test]
    fn test_comparison_operators() {
        // Test all 6 comparison operators
        let code = "
            let ok = 1;
            if 5 > 3 {} else { ok = 0; }
            if 3 >= 3 {} else { ok = 0; }
            if 2 <= 3 {} else { ok = 0; }
            if 3 != 4 {} else { ok = 0; }
            if 5 == 5 {} else { ok = 0; }
            if 2 < 3 {} else { ok = 0; }
            // Negative cases
            if 3 > 5 { ok = 0; }
            if 2 >= 3 { ok = 0; }
            if 4 <= 3 { ok = 0; }
            if 5 != 5 { ok = 0; }
            if ok == 1 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_bitwise_operators() {
        let code = "
            let a = 5 & 3;   // 1
            let b = 5 | 3;   // 7
            let c = 5 ^ 3;   // 6
            let d = 1 << 4;  // 16
            let e = 16 >> 2; // 4
            let f = ~0;      // -1
            if a == 1 {
                if b == 7 {
                    if c == 6 {
                        if d == 16 {
                            if e == 4 {
                                if f == -1 {
                                    return 1;
                                }
                            }
                        }
                    }
                }
            }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_nested_objects() {
        let code = r#"
            let inner = { val: 100 };
            let outer = { child: inner };
            let result = outer.child.val;
            if result == 100 { return 1; }
            return 0;
        "#;
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_string_values() {
        let code = r#"
            let a = "hello";
            let b = " world";
            let c = a + b;
            if c == "hello world" { return 1; }
            return 0;
        "#;
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_simple_closure() {
        let code = "
            fn make_counter() {
                let count = 0;
                fn inc() {
                    count = count + 1;
                }
                fn get() {
                    return count;
                }
                inc();
                inc();
                return get();
            }
            let result = make_counter();
            if result == 2 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_nested_closure() {
        let code = "
            fn outer() {
                let x = 10;
                fn middle() {
                    fn inner() {
                        return x;
                    }
                    return inner();
                }
                return middle();
            }
            let result = outer();
            if result == 10 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_closure_captures_through_non_capturing_intermediate() {
        // middle doesn't reference `x` directly, but inner does — so middle
        // must pass `x` through as an upvalue to inner.  outer() returns the
        // inner closure; calling f() yields x = 42.
        let code = "
            fn outer() {
                let x = 42;
                fn middle() {
                    fn inner() {
                        return x;
                    }
                    return inner;
                }
                return middle();
            }
            let f = outer();
            let result = f();
            if result == 42 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_closure_with_multiple_upvalues() {
        let code = "
            fn make_adder() {
                let a = 5;
                let b = 7;
                fn add() {
                    return a + b;
                }
                return add();
            }
            let result = make_adder();
            if result == 12 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- Array literal tests ----

    #[test]
    fn test_array_literal_basic() {
        let code = "
            let a = [1, 2, 3];
            return 1;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_array_literal_strings() {
        let code = r#"
            let a = ["hello", "world"];
            return 1;
        "#;
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_array_literal_mixed() {
        let code = r#"
            let a = [1, "two", 3];
            return 1;
        "#;
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_array_literal_empty() {
        let code = "
            let a = [];
            return 1;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_array_literal_trailing_comma() {
        let code = "
            let a = [1, 2, 3, ];
            return 1;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_array_literal_single_element() {
        let code = "
            let a = [42];
            return 1;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_array_literal_with_expressions() {
        let code = "
            let x = 10;
            let a = [x, x + 1, x + 2];
            return 1;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- Builtin function tests ----

    #[test]
    fn test_builtin_print() {
        let code = r#"
            print("hello");
            return 42;
        "#;
        assert_eq!(run_script(code).unwrap(), 42);
    }

    #[test]
    fn test_builtin_print_multiple_args() {
        let code = r#"
            print(1, "two", 3);
            return 7;
        "#;
        assert_eq!(run_script(code).unwrap(), 7);
    }

    #[test]
    fn test_builtin_print_from_function() {
        let code = r#"
            fn greet(name) {
                print("Hello");
            }
            greet("World");
            return 1;
        "#;
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_undefined_function_error() {
        let code = "
            nonexistent();
        ";
        assert!(run_script(code).is_err());
    }

    // ---- Try/catch/finally via direct bytecode path ----

    #[test]
    fn test_try_catch_direct() {
        let code = r#"
            try {
                throw "error";
            } catch (e) {
                let handled = 1;
            }
            return 1;
        "#;
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_try_finally_direct() {
        let code = "
            let ran = 0;
            try {
                throw \"oops\";
            } finally {
                ran = 1;
            }
        ";
        assert!(run_script(code).is_err());
    }

    #[test]
    fn test_try_catch_finally_direct() {
        let code = r#"
            let finally_ran = 0;
            try {
                throw "boom";
            } catch (e) {
                let caught = 1;
            } finally {
                finally_ran = 1;
            }
            if finally_ran == 1 { return 42; }
            return 0;
        "#;
        assert_eq!(run_script(code).unwrap(), 42);
    }

    #[test]
    fn test_nested_try_direct() {
        let code = r#"
            let outer_caught = 0;
            try {
                try {
                    throw "inner";
                } catch (e) {
                    outer_caught = 1;
                }
            } catch (e) {
                outer_caught = 2;
            }
            if outer_caught == 1 { return 1; }
            return 0;
        "#;
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_throw_without_try() {
        let code = r#"
            throw "unhandled";
        "#;
        assert!(run_script(code).is_err());
    }

    #[test]
    fn test_try_without_catch_or_finally_error() {
        let source = "
            try {
                let x = 1;
            }
        ";
        // This should fail at parse time (try needs catch or finally)
        let module = compile_to_module(source);
        assert!(module.is_err());
    }

    // ---- Export function flag tests ----

    #[test]
    fn test_export_fn_sets_flag() {
        let source = "
            export fn hello() {
                return 42;
            }
        ";
        let module = compile_to_module(source).unwrap();
        let has_exported = module.functions.iter().any(|f| f.is_exported());
        assert!(has_exported, "expected at least one function with FUNC_EXPORTED flag");
    }

    #[test]
    fn test_fn_decl_does_not_set_export_flag() {
        let source = "
            fn hello() {
                return 42;
            }
        ";
        let module = compile_to_module(source).unwrap();
        let has_exported = module.functions.iter().any(|f| f.is_exported());
        assert!(!has_exported, "fn decl should not set FUNC_EXPORTED flag");
    }

    // ---- Import/export compiler tests ----

    /// Helper: compile main source with `import`, pre-load a library module,
    /// run the VM, and return the exit code.
    fn run_import_script(
        main_source: &str,
        lib_name: &str,
        lib_module: crate::module::Module,
    ) -> Result<i64, String> {
        let bytecode = compile_to_bytes(main_source)?;
        let mut vm = crate::vm::VM::new(bytecode);
        vm.loaded_modules.insert(lib_name.to_string(), lib_module);
        vm.run()
    }

    /// Helper: build a tiny library module with exported functions.
    /// Each entry is `(name, return_value)`.
    fn make_lib(exports: &[(&str, i64)]) -> crate::module::Module {
        use crate::module::{Constant, ExceptionTable, Function, Module, FUNC_EXPORTED};
        let mut lib = Module::new("lib".to_string(), 1);
        for (name, val) in exports {
            let val_idx = lib.add_constant(Constant::Integer(*val)) as u32;
            let mut instrs = Vec::new();
            instrs.push(OpCode::CONST as u8);
            instrs.extend_from_slice(&val_idx.to_le_bytes());
            instrs.push(OpCode::RET as u8);
            let scoped = format!("main_{}", name);
            lib.add_function(
                Function::new(scoped, 0, 0, instrs, ExceptionTable::new())
                    .with_flags(FUNC_EXPORTED),
            );
        }
        lib
    }

    #[test]
    fn test_import_and_call_function() {
        let main_src = r#"
            import { greet } from "lib";
            let x = greet();
            if x == 42 { return 1; }
            return 0;
        "#;
        let lib = make_lib(&[("greet", 42)]);
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_import_multiple_functions() {
        let main_src = r#"
            import { foo, bar, baz } from "lib";
            let sum = foo() + bar() + baz();
            if sum == 60 { return 1; }
            return 0;
        "#;
        let lib = make_lib(&[("foo", 10), ("bar", 20), ("baz", 30)]);
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_import_non_exported_returns_null() {
        let main_src = r#"
            import { secret } from "lib";
            if secret == null { return 1; }
            return 0;
        "#;
        // lib has no exported function named "secret"
        let lib = make_lib(&[("greet", 42)]);
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_import_function_with_argument() {
        // Build a lib with a function that reads its argument.
        // fn double(x) { return x * 2; }
        // In scoped form: main_double
        use crate::module::{Constant, ExceptionTable, Function, Module, FUNC_EXPORTED};
        let mut lib = Module::new("lib".to_string(), 1);
        let mut instrs = Vec::new();
        // LOAD 0 (the argument), DUP, ADD (x + x = x * 2), RET
        instrs.push(OpCode::LOAD as u8);
        instrs.extend_from_slice(&0u32.to_le_bytes());
        instrs.push(OpCode::DUP as u8);
        instrs.push(OpCode::ADD as u8);
        instrs.push(OpCode::RET as u8);
        lib.add_function(
            Function::new("main_double".to_string(), 1, 0, instrs, ExceptionTable::new())
                .with_flags(FUNC_EXPORTED),
        );

        let main_src = r#"
            import { double } from "lib";
            let x = double(7);
            if x == 14 { return 1; }
            return 0;
        "#;
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_import_chain() {
        // main imports from mod_a, mod_a's function uses mod_b internally
        // But at the YS source level, import chain means main imports from A
        // which was compiled from a file that itself imports from B.
        // For the compiler test, we test: main imports two different modules.
        use crate::module::{Constant, ExceptionTable, Function, Module, FUNC_EXPORTED};
        let mut lib_a = Module::new("lib_a".to_string(), 1);
        let val_idx = lib_a.add_constant(Constant::Integer(100)) as u32;
        let mut instrs = Vec::new();
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&val_idx.to_le_bytes());
        instrs.push(OpCode::RET as u8);
        lib_a.add_function(
            Function::new("main_get_a".to_string(), 0, 0, instrs, ExceptionTable::new())
                .with_flags(FUNC_EXPORTED),
        );

        let mut lib_b = Module::new("lib_b".to_string(), 1);
        let val_idx = lib_b.add_constant(Constant::Integer(200)) as u32;
        let mut instrs = Vec::new();
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&val_idx.to_le_bytes());
        instrs.push(OpCode::RET as u8);
        lib_b.add_function(
            Function::new("main_get_b".to_string(), 0, 0, instrs, ExceptionTable::new())
                .with_flags(FUNC_EXPORTED),
        );

        let main_src = r#"
            import { get_a } from "lib_a";
            import { get_b } from "lib_b";
            let x = get_a() + get_b();
            if x == 300 { return 1; }
            return 0;
        "#;
        let bytecode = compile_to_bytes(main_src).unwrap();
        let mut vm = crate::vm::VM::new(bytecode);
        vm.loaded_modules.insert("lib_a".to_string(), lib_a);
        vm.loaded_modules.insert("lib_b".to_string(), lib_b);
        assert_eq!(vm.run().unwrap(), 1);
    }

    #[test]
    fn test_reimport_same_module() {
        // Import different names from the same module — verifies ModuleRef reuse.
        let lib = make_lib(&[("greet", 42), ("farewell", 99)]);
        let main_src = r#"
            import { greet } from "lib";
            import { farewell } from "lib";
            let a = greet() + farewell();
            if a == 141 { return 1; }
            return 0;
        "#;
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_import_empty_module() {
        // Import from a module with no exported functions.
        let main_src = r#"
            import { anything } from "lib";
            if anything == null { return 1; }
            return 0;
        "#;
        let lib = make_lib(&[]);
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_multiple_exports() {
        let main_src = r#"
            import { a, b, c } from "lib";
            let sum = a() + b() + c();
            if sum == 9 { return 1; }
            return 0;
        "#;
        let lib = make_lib(&[("a", 1), ("b", 3), ("c", 5)]);
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_export_fn_compiles_and_runs() {
        // Verify that `export fn` compiles and runs (even without import).
        let source = "
            export fn hello() {
                return 42;
            }
            let x = hello();
            if x == 42 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(source).unwrap(), 1);
    }

    #[test]
    fn test_import_missing_module_error() {
        // Import from a module that was never pre-loaded.
        let main_src = r#"
            import { foo } from "nonexistent";
            return 0;
        "#;
        assert!(run_script(main_src).is_err());
    }

    // ---- Module-as import tests ----

    #[test]
    fn test_import_module_as_parse() {
        // Verify the parser produces an ImportModule node (compiles without error).
        let source = r#"import "math" as m"#;
        let module = compile_to_module(source).unwrap();
        // Should have a main function with LOAD_MODULE + STORE instructions.
        let func = &module.functions[0];
        assert!(!func.instructions.is_empty(), "should compile to bytecode");
    }

    #[test]
    fn test_import_module_as_and_call_method() {
        let lib = make_lib(&[("double", 42), ("answer", 99)]);
        let main_src = r#"
            import "lib" as mod
            let x = mod.double()
            let y = mod.answer()
            if x == 42 { if y == 99 { return 1; } }
            return 0;
        "#;
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_import_module_as_non_exported_returns_null() {
        let lib = make_lib(&[("greet", 42)]);
        let main_src = r#"
            import "lib" as m
            if m.nonexistent == null { return 1; }
            return 0;
        "#;
        assert_eq!(run_import_script(main_src, "lib", lib).unwrap(), 1);
    }

    #[test]
    fn test_import_module_as_multiple_modules() {
        use crate::module::{Constant, ExceptionTable, Function, Module, FUNC_EXPORTED};
        let mut lib_a = Module::new("lib_a".to_string(), 1);
        let val_idx = lib_a.add_constant(Constant::Integer(10)) as u32;
        let mut instrs = Vec::new();
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&val_idx.to_le_bytes());
        instrs.push(OpCode::RET as u8);
        lib_a.add_function(
            Function::new("main_get_a".to_string(), 0, 0, instrs, ExceptionTable::new())
                .with_flags(FUNC_EXPORTED),
        );

        let mut lib_b = Module::new("lib_b".to_string(), 1);
        let val_idx = lib_b.add_constant(Constant::Integer(20)) as u32;
        let mut instrs = Vec::new();
        instrs.push(OpCode::CONST as u8);
        instrs.extend_from_slice(&val_idx.to_le_bytes());
        instrs.push(OpCode::RET as u8);
        lib_b.add_function(
            Function::new("main_get_b".to_string(), 0, 0, instrs, ExceptionTable::new())
                .with_flags(FUNC_EXPORTED),
        );

        let main_src = r#"
            import "lib_a" as a
            import "lib_b" as b
            let sum = a.get_a() + b.get_b()
            if sum == 30 { return 1; }
            return 0;
        "#;
        let bytecode = compile_to_bytes(main_src).unwrap();
        let mut vm = crate::vm::VM::new(bytecode);
        vm.loaded_modules.insert("lib_a".to_string(), lib_a);
        vm.loaded_modules.insert("lib_b".to_string(), lib_b);
        assert_eq!(vm.run().unwrap(), 1);
    }

    #[test]
    fn test_import_module_as_missing_module_error() {
        let main_src = r#"
            import "nonexistent" as m
            return 0;
        "#;
        assert!(run_script(main_src).is_err());
    }

    // ---- Edge case: empty program ----

    #[test]
    fn test_empty_program_returns_zero() {
        assert_eq!(run_script("").unwrap(), 0);
    }

    // ---- Nested function scoping ----

    #[test]
    fn test_nested_function_scoped_name() {
        let source = "
            fn outer() {
                fn inner() {
                    return 99;
                }
                return inner();
            }
            let x = outer();
            if x == 99 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(source).unwrap(), 1);
    }

    // ---- Logical shift right (>>>) ----

    #[test]
    fn test_logical_shift_right_positive() {
        // For non-negative values >>> behaves like >>.
        let source = "
            let a = 8 >>> 1
            let b = 1024 >>> 3
            if a == 4 { if b == 128 { return 1; } }
            return 0;
        ";
        assert_eq!(run_script(source).unwrap(), 1);
    }

    #[test]
    fn test_logical_shift_right_negative() {
        // >>> shifts as unsigned (no sign-extension), unlike arithmetic >>.
        let source = "
            let lsr = -16 >>> 1
            let asr = -16 >> 1
            if lsr == 9223372036854775800 { if asr == -8 { return 1; } }
            return 0;
        ";
        assert_eq!(run_script(source).unwrap(), 1);
    }

    // ---- Module init & function naming ----

    #[test]
    fn test_module_init_function_naming() {
        let source = "
            fn a() { return 1; }
            fn b() {
                fn c() { return 2; }
                let lam = (x) => x;
                return c() + lam(0);
            }
            let top_lambda = (x) => x;
            return 0;
        ";
        let module = compile_to_module(source).unwrap();

        // Module-level code function is __init__@0 and sits at index 0.
        assert_eq!(module.functions[0].name, "__init__@0");

        // Module-level functions are NOT prefixed with __init__@0.
        assert!(module.functions.iter().any(|f| f.name == "a"),
            "module fn 'a' should be unprefixed");
        assert!(module.functions.iter().any(|f| f.name == "b"),
            "module fn 'b' should be unprefixed");

        // Nested functions are joined with '$' from the module-level function.
        assert!(module.functions.iter().any(|f| f.name == "b$c"),
            "nested fn inside 'b' should be named 'b$c'");
        assert!(module.functions.iter().any(|f| f.name.starts_with("b$__lambda_")),
            "lambda inside 'b' should be prefixed 'b$__lambda_N'");
        assert!(module.functions.iter().any(|f| f.name.starts_with("__init__@0$__lambda_")),
            "module-level lambda should be prefixed with '__init__@0$'");
    }

    // ---- Regression: catch variable not treated as capture ----

    #[test]
    fn test_catch_variable_not_captured() {
        // catch (e) declares e as a local, not a capture from enclosing scope.
        let source = r#"
            const x = 4;
            fn test() {
                let y = 11;
                fn test2() {
                    try {
                        if (x == 4) { throw "error"; }
                    } catch (e) {
                        let handled = e;
                    }
                    return x + y;
                }
                return test2;
            }
            let f = test();
            let a = f();
            if a == 15 { return 1; }
            return 0;
        "#;
        assert_eq!(run_script(source).unwrap(), 1);
    }

    #[test]
    fn test_catch_variable_rethrow_compiles() {
        // The original bug report: re-throwing the catch variable.
        let source = r#"
            const x = 4;
            fn test() {
                let y = 11;
                fn test2() {
                    try {
                        if (x == 4) { throw "error"; }
                    } catch (e) {
                        throw e;
                    }
                    return x + y;
                }
                return test2;
            }
            let f = test();
            let a = f();
        "#;
        // This should compile but throw at runtime (uncaught exception)
        assert!(run_script(source).is_err());
    }

    #[test]
    fn test_nested_try_catch_variables_independent() {
        // Two nested try blocks each have their own catch variable.
        let source = r#"
            let result = 0;
            try {
                try {
                    throw "inner";
                } catch (e1) {
                    result = 1;
                }
            } catch (e2) {
                result = 2;
            }
            if result == 1 { return 42; }
            return 0;
        "#;
        assert_eq!(run_script(source).unwrap(), 42);
    }

    // ---- Optional braces after if ----

    #[test]
    fn test_if_single_stmt_no_braces() {
        let code = "
            let x = 0;
            if 1 == 1
                x = 42;
            if x == 42 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_if_else_single_stmt_no_braces() {
        let code = "
            let x = 0;
            if 1 == 0
                x = 1;
            else
                x = 42;
            if x == 42 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_if_else_if_single_stmt_no_braces() {
        let code = "
            let x = 0;
            if x == 1
                x = 1;
            else if x == 0
                x = 2;
            else
                x = 3;
            if x == 2 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- Range-based for loop tests ----

    #[test]
    fn test_for_range_basic() {
        let code = "
            let sum = 0;
            for i in 0..5 {
                sum = sum + i;
            }
            if sum == 10 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_for_infinite_loop() {
        let code = "
            let x = 0;
            for {
                x = x + 1;
                if x == 10 { break; }
            }
            if x == 10 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_for_range_with_expressions() {
        let code = "
            let a = 5;
            let b = 10;
            let count = 0;
            for i in a..b {
                count = count + 1;
            }
            if count == 5 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- Assignment operator tests ----

    #[test]
    fn test_plus_eq() {
        let code = "
            let x = 10;
            x += 5;
            if x == 15 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_minus_eq() {
        let code = "
            let x = 10;
            x -= 3;
            if x == 7 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_star_eq() {
        let code = "
            let x = 3;
            x *= 4;
            if x == 12 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_slash_eq() {
        let code = "
            let x = 20;
            x /= 4;
            if x == 5 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_compound_assign_in_loop() {
        let code = "
            let sum = 0;
            for i in 1..6 {
                sum += i;
            }
            if sum == 15 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_bitwise_compound_assign() {
        let code = "
            let x = 5;
            x |= 2;
            let y = 5;
            y &= 3;
            let z = 5;
            z ^= 3;
            if x == 7 { if y == 1 { if z == 6 { return 1; } } }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_shift_compound_assign() {
        let code = "
            let x = 1;
            x <<= 4;
            let y = 16;
            y >>= 2;
            if x == 16 { if y == 4 { return 1; } }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- Boolean literal tests ----

    #[test]
    fn test_bool_true_literal() {
        let code = "
            let x = true;
            if x { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_bool_false_literal() {
        let code = "
            let x = false;
            if x { return 0; }
            return 1;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_bool_comparison_result() {
        let code = "
            let x = 5 == 5;
            if x { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_bool_not_operator() {
        let code = "
            let x = 0;
            if !x { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_bool_with_arithmetic() {
        let code = "
            let x = true;
            let y = x + 1;
            if y == 2 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_bool_eq() {
        let code = "
            let a = true;
            let b = true;
            let c = false;
            if a == b { if a != c { return 1; } }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- Multi-variable declaration tests ----

    #[test]
    fn test_let_multi() {
        let code = "
            let x = 1, y = 2, z = 3;
            if x + y + z == 6 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_const_multi() {
        let code = "
            const a = 10, b = 20;
            if a + b == 30 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_let_multi_single() {
        let code = "
            let x = 42;
            if x == 42 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- For-each over array/object tests ----

    #[test]
    fn test_for_each_array() {
        let code = "
            let arr = [1, 2, 3];
            let sum = 0;
            for e in arr {
                sum += e;
            }
            if sum == 6 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_for_each_object() {
        let code = "
            let obj = { a: 1, b: 2, c: 3 };
            let sum = 0;
            for k, v in obj {
                sum += v;
            }
            if sum == 6 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_for_each_array_break() {
        let code = "
            let arr = [1, 2, 3, 4, 5];
            let sum = 0;
            for e in arr {
                if e == 4 { break; }
                sum += e;
            }
            if sum == 6 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }
}
