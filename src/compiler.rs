use std::collections::HashMap;
use std::rc::Rc;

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
    // Identifier
    Ident(String),
    // Keywords
    Let, Const, If, Else, For, Continue, Break, Return, Fn, Try, Catch, Finally,
    // Operators
    Plus, Minus, Star, Slash,
    Eq, EqEq, BangEq,
    Lt, LtEq, Gt, GtEq,
    Amp, Pipe, Caret, Tilde,
    LtLt, GtGt,
    And, Or, Not,
    // Delimiters
    LParen, RParen, LBrace, RBrace,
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
                ',' => { self.advance(); Token::Comma }
                ';' => { self.advance(); Token::Semicolon }
                '.' => { self.advance(); Token::Dot }
                ':' => { self.advance(); Token::Colon }
                '+' => { self.advance(); Token::Plus }
                '-' => { self.advance(); Token::Minus }
                '*' => { self.advance(); Token::Star }
                '/' => { self.advance(); Token::Slash }
                '~' => { self.advance(); Token::Tilde }
                '^' => { self.advance(); Token::Caret }
                '&' => {                    
                    self.advance(); 
                    if self.peek() == Some('&') { self.advance(); Token::And }
                    else { Token::Amp }
                 }
                '|' => { 
                    self.advance();
                    if self.peek() == Some('|') { self.advance(); Token::Or }
                    else { Token::Pipe }
                }
                '=' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::EqEq }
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
                    else if self.peek() == Some('<') { self.advance(); Token::LtLt }
                    else { Token::Lt }
                }
                '>' => {
                    self.advance();
                    if self.peek() == Some('=') { self.advance(); Token::GtEq }
                    else if self.peek() == Some('>') { self.advance(); Token::GtGt }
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
            else if c == '.' && !is_float { is_float = true; num.push(self.advance()); }
            else { break; }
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
    Add, Sub, Mul, Div,
    Eq, NotEq, Lt, LtEq, Gt, GtEq,
    BitAnd, BitOr, BitXor, Shl, Shr,
    And, Or, Not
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
    Ident(String),
    Binary { op: BinOp, left: Box<Expr>, right: Box<Expr> },
    Unary { op: UnOp, operand: Box<Expr> },
    Call { name: String, args: Vec<Expr> },
    ObjectLit(Vec<(String, Expr)>),
    FieldAccess { object: Box<Expr>, field: String },
    // FnExpr { name: String, params: Vec<String>, body: Vec<Stmt> },  // Closure/function expression
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let { name: String, value: Expr },
    Const { name: String, value: Expr },
    Assign { name: String, value: Expr },
    FieldAssign { object: Expr, field: String, value: Expr },
    If {
        condition: Expr,
        then_block: Vec<Stmt>,
        else_if_blocks: Vec<(Expr, Vec<Stmt>)>,
        else_block: Option<Vec<Stmt>>,
    },
    For {
        init: Option<Box<Stmt>>,
        condition: Option<Expr>,
        update: Option<Box<Stmt>>,
        body: Vec<Stmt>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    ExprStmt(Expr),
    FnDecl { name: String, params: Vec<String>, body: Vec<Stmt> },
    Try {
        try_block: Vec<Stmt>,
        catch_block: Option<(String, Vec<Stmt>)>, // variable name and block
        finally_block: Option<Vec<Stmt>>,
    },
    Throw(Expr),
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
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, String> {
        match self.peek().clone() {
            Token::Fn => self.parse_fn_decl(),
            Token::Let => self.parse_let(),
            Token::Const => self.parse_const(),
            Token::If => self.parse_if(),
            Token::For => self.parse_for(),
            Token::Return => self.parse_return(),
            Token::Try => self.parse_try(),
            Token::Break => { let _ = self.line(); self.advance(); self.expect(&Token::Semicolon)?; Ok(Stmt::Break) }
            Token::Continue => { let _ = self.line(); self.advance(); self.expect(&Token::Semicolon)?; Ok(Stmt::Continue) }
            Token::Ident(name) if name == "throw" => self.parse_throw(),
            _ => self.parse_assign_or_expr_stmt(true),
        }
    }

    fn parse_throw(&mut self) -> Result<Stmt, String> {
        self.advance(); // consume throw
        let expr = self.parse_expr()?;
        self.expect(&Token::Semicolon)?;
        Ok(Stmt::Throw(expr))
    }

    fn parse_fn_decl(&mut self) -> Result<Stmt, String> {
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
        Ok(Stmt::FnDecl { name, params, body })
    }

    fn parse_let(&mut self) -> Result<Stmt, String> {
        self.advance(); // consume let
        let name = self.expect_ident()?;
        self.expect(&Token::Eq)?;
        let value = self.parse_expr()?;
        self.expect(&Token::Semicolon)?;
        Ok(Stmt::Let { name, value })
    }

    fn parse_const(&mut self) -> Result<Stmt, String> {
        self.advance(); // consume const
        let name = self.expect_ident()?;
        self.expect(&Token::Eq)?;
        let value = self.parse_expr()?;
        self.expect(&Token::Semicolon)?;
        Ok(Stmt::Const { name, value })
    }

    fn parse_if(&mut self) -> Result<Stmt, String> {
        self.advance(); // consume if
        let condition = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let mut else_if_blocks = Vec::new();
        let mut else_block = None;
        while *self.peek() == Token::Else {
            self.advance(); // consume else
            if *self.peek() == Token::If {
                self.advance(); // consume if
                let cond = self.parse_expr()?;
                let block = self.parse_block()?;
                else_if_blocks.push((cond, block));
            } else {
                else_block = Some(self.parse_block()?);
                break;
            }
        }
        Ok(Stmt::If { condition, then_block, else_if_blocks, else_block })
    }

    fn parse_for(&mut self) -> Result<Stmt, String> {
        self.advance(); // consume for
        // init
        let init = if *self.peek() == Token::Semicolon {
            None
        } else if *self.peek() == Token::Let {
            self.advance(); // consume let
            let name = self.expect_ident()?;
            self.expect(&Token::Eq)?;
            let value = self.parse_expr()?;
            Some(Box::new(Stmt::Let { name, value }))
        } else {
            let expr = self.parse_expr()?;
            if *self.peek() == Token::Eq {
                self.advance();
                let value = self.parse_expr()?;
                if let Expr::Ident(name) = expr {
                    Some(Box::new(Stmt::Assign { name, value }))
                } else {
                    return Err(format!("Invalid for-loop init assignment on line {}", self.line()));
                }
            } else {
                Some(Box::new(Stmt::ExprStmt(expr)))
            }
        };
        self.expect(&Token::Semicolon)?;
        // condition
        let condition = if *self.peek() == Token::Semicolon { None } else { Some(self.parse_expr()?) };
        self.expect(&Token::Semicolon)?;
        // update
        let update = if *self.peek() == Token::LBrace {
            None
        } else {
            let expr = self.parse_expr()?;
            if *self.peek() == Token::Eq {
                self.advance();
                let value = self.parse_expr()?;
                match expr {
                    Expr::Ident(name) => Some(Box::new(Stmt::Assign { name, value })),
                    Expr::FieldAccess { object, field } => {
                        Some(Box::new(Stmt::FieldAssign { object: *object, field, value }))
                    }
                    _ => return Err(format!("Invalid for-loop update on line {}", self.line())),
                }
            } else {
                Some(Box::new(Stmt::ExprStmt(expr)))
            }
        };
        let body = self.parse_block()?;
        Ok(Stmt::For { init, condition, update, body })
    }

    fn parse_return(&mut self) -> Result<Stmt, String> {
        self.advance(); // consume return
        if *self.peek() == Token::Semicolon {
            self.advance();
            Ok(Stmt::Return(None))
        } else {
            let expr = self.parse_expr()?;
            self.expect(&Token::Semicolon)?;
            Ok(Stmt::Return(Some(expr)))
        }
    }

    fn parse_try(&mut self) -> Result<Stmt, String> {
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
        })
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect(&Token::LBrace)?;
        let mut stmts = Vec::new();
        while *self.peek() != Token::RBrace {
            if *self.peek() == Token::Eof {
                return Err(format!("Unterminated block, expected '}}' on line {}", self.line()));
            }
            stmts.push(self.parse_stmt()?);
        }
        self.expect(&Token::RBrace)?;
        Ok(stmts)
    }

    fn parse_assign_or_expr_stmt(&mut self, expect_semi: bool) -> Result<Stmt, String> {
        let expr = self.parse_expr()?;
        if *self.peek() == Token::Eq {
            self.advance();
            let value = self.parse_expr()?;
            if expect_semi { self.expect(&Token::Semicolon)?; }
            match expr {
                Expr::Ident(name) => Ok(Stmt::Assign { name, value }),
                Expr::FieldAccess { object, field } => {
                    Ok(Stmt::FieldAssign { object: *object, field, value })
                }
                _ => Err(format!("Invalid assignment target on line {}", self.line())),
            }
        } else {
            if expect_semi { self.expect(&Token::Semicolon)?; }
            Ok(Stmt::ExprStmt(expr))
        }
    }

    // ---- Expression Parsing (Precedence Climbing) ----

    fn parse_expr(&mut self) -> Result<Expr, String> { self.parse_or() }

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
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right) };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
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
                    // Function call: expr must be Ident
                    let name = match expr {
                        Expr::Ident(ref n) => n.clone(),
                        _ => return Err(format!("Cannot call non-identifier on line {}", self.line())),
                    };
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
                    expr = Expr::Call { name, args };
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
            Token::Ident(name) => { self.advance(); Ok(Expr::Ident(name)) }
            Token::LParen => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect(&Token::RParen)?;
                Ok(expr)
            }
            Token::LBrace => self.parse_object_lit(),
            _ => Err(format!("Unexpected token {:?} on line {}", self.peek(), line)),
        }
    }

    fn parse_object_lit(&mut self) -> Result<Expr, String> {
        self.advance(); // consume {
        let mut fields = Vec::new();
        if *self.peek() != Token::RBrace {
            let key = self.expect_ident()?;
            self.expect(&Token::Colon)?;
            let value = self.parse_expr()?;
            fields.push((key, value));
            while *self.peek() == Token::Comma {
                self.advance();
                if *self.peek() == Token::RBrace { break; } // trailing comma
                let key = self.expect_ident()?;
                self.expect(&Token::Colon)?;
                let value = self.parse_expr()?;
                fields.push((key, value));
            }
        }
        self.expect(&Token::RBrace)?;
        Ok(Expr::ObjectLit(fields))
    }
}

// ===== Code Generator =====

struct VarInfo {
    slot: usize,
    is_const: bool,
}

struct Scope {  
    parent: Option<Rc<Scope>>,
    vars: Vec<HashMap<String, VarInfo>>,
    next_slot: usize,
    loop_stack: Vec<(String, String)>, // (continue_label, break_label)
}

impl Scope {
    fn new() -> Self {
        Scope {parent: None, vars: vec![HashMap::new()], next_slot: 0, loop_stack: Vec::new() }
    }

    fn with_params(parent:Option<Rc<Scope>>, params: &[String]) -> Self {
        let mut map = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            map.insert(p.clone(), VarInfo { slot: i, is_const: false});
        }
        Scope {
            parent,
            vars: vec![map],
            next_slot: params.len(),
            loop_stack: Vec::new()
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

    fn lookup(&self, name: &str) -> Option<&VarInfo> {
        for scope in self.vars.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info);
            }
        }
        None
    }
}

struct CodeGen<'a> {
    output: Vec<String>,
    label_counter: usize,
    // functions: HashMap<String, usize>, // name -> param count
    globals: HashMap<&'a String, &'a Stmt>
}

impl<'a> CodeGen<'a> {
    fn new() -> Self {
        CodeGen { output: Vec::new(), label_counter: 0, globals: HashMap::new() }
    }

    fn emit(&mut self, line: &str) {
        self.output.push(line.to_string());
    }

    fn new_label(&mut self, prefix: &str) -> String {
        let label = format!("__{}{}", prefix, self.label_counter);
        self.label_counter += 1;
        label
    }

    fn gen_closure(&mut self, parent_scope:Option<&Scope>, name: &str, params: &[String], body: &[Stmt]) -> Result<(), String> {
        Ok(())
    }

    fn generate(&mut self, program: Vec<&'a Stmt>) -> Result<String, String> {
        // Separate function declarations from top-level statements
        // let mut fn_decls = Vec::new();
        // let mut var_decls = Vec::new();
        // let mut other = Vec::new();
        // for stmt in program {
        //     match stmt {
        //         Stmt::FnDecl { name, .. } => {self.globals.insert(name,  &stmt);}
        //         Stmt::Let { name, .. } => {self.globals.insert(name, &stmt);}
        //         Stmt::Const { name, ..} => {self.globals.insert(name, &stmt);}
        //          s => other.push(s),
        //         }
        //     }
            
        // self.emit("jmp __main");
        // let globals: Vec<&Stmt> = self.globals.values().copied().collect();
        // for stmt in globals {
        //     match stmt {
        //         Stmt::Let {..}   | Stmt::Const { .. } => {
        //             self.gen_stmt(stmt, None)?;
        //         }
    
        //         Stmt::FnDecl { name, params, body } => {
        //             self.emit(&format!("__fn_{}:", name));
        //             let mut fs = Scope::with_params(params);
        //             self.gen_stmts(body, &mut fs)?;
        //             self.emit("const null");
        //             self.emit("ret");
        //         },
        //         s => panic!("Unexpected global statement: {:?}", s),
        //     }
        // }
        
        // // Generate main
        // self.emit("__main:");
        // self.gen_stmts(&other, None)?;
        // self.emit("halt 0");

        // Ok(self.output.join("\n"))
        Err("not implemented".to_string())
    }

    fn gen_stmts(&mut self, stmts: &[Stmt], mut scope: Option<&mut Scope>) -> Result<(), String> {
        for stmt in stmts {
            self.gen_stmt(stmt, scope.as_deref_mut())?;
        }
        Ok(())
    }

    fn gen_stmt(&mut self, stmt: &Stmt, mut scope: Option<&mut Scope>) -> Result<(), String> {
        // match stmt {
        //     Stmt::Let { name, value } => {
        //         self.gen_expr(value, scope.as_deref_mut())?;
        //         let slot = scope.declare(name, false)?;
        //         if scope.is_top_level {
        //             self.emit(&format!("gstore \"{}\"", escape_string(name)));
        //         } else {
        //             self.emit(&format!("store {}", slot));
        //         }
        //     }
        //     Stmt::Const { name, value } => {
        //         self.gen_expr(value, scope)?;
        //         let slot = scope.declare(name, true)?;
        //         if scope.is_top_level {
        //             self.emit(&format!("gstore \"{}\"", escape_string(name)));
        //         } else {
        //             self.emit(&format!("store {}", slot));
        //         }
        //     }
        //     Stmt::Assign { name, value } => {
        //         let info = scope.lookup(name)
        //             .ok_or_else(|| format!("Undefined variable '{}'", name))?;
        //         if info.is_const {
        //             return Err(format!("Cannot reassign const variable '{}'", name));
        //         }
        //         let is_global = info.is_global;
        //         let slot = info.slot;
        //         self.gen_expr(value, scope)?;
        //         if is_global {
        //             self.emit(&format!("gstore \"{}\"", escape_string(name)));
        //         } else {
        //             self.emit(&format!("store {}", slot));
        //         }
        //     }
        //     Stmt::FieldAssign { object, field, value } => {
        //         self.gen_expr(object, scope)?;
        //         self.emit(&format!("const \"{}\"", escape_string(field)));
        //         self.gen_expr(value, scope)?;
        //         self.emit("setattr");
        //     }
        //     Stmt::If { condition, then_block, else_if_blocks, else_block } => {
        //         let end_label = self.new_label("if_end_");
        //         let mut next_label = self.new_label("if_elif_");

        //         // if
        //         self.gen_expr(condition, scope)?;
        //         self.emit(&format!("jz {}", next_label));
        //         scope.push();
        //         self.gen_stmts(then_block, scope)?;
        //         scope.pop();
        //         self.emit(&format!("jmp {}", end_label));

        //         // else if
        //         for (cond, block) in else_if_blocks {
        //             self.emit(&format!("{}:", next_label));
        //             next_label = self.new_label("if_elif_");
        //             self.gen_expr(cond, scope)?;
        //             self.emit(&format!("jz {}", next_label));
        //             scope.push();
        //             self.gen_stmts(block, scope)?;
        //             scope.pop();
        //             self.emit(&format!("jmp {}", end_label));
        //         }

        //         self.emit(&format!("{}:", next_label));
        //         // else
        //         if let Some(block) = else_block {
        //             scope.push();
        //             self.gen_stmts(block, scope)?;
        //             scope.pop();
        //         }
        //         self.emit(&format!("{}:", end_label));
        //     }
        //     Stmt::For { init, condition, update, body } => {
        //         let start_label = self.new_label("loop_start_");
        //         let cont_label = self.new_label("loop_cont_");
        //         let end_label = self.new_label("loop_end_");

        //         scope.push();
        //         scope.loop_stack.push((cont_label.clone(), end_label.clone()));

        //         if let Some(init) = init {
        //             self.gen_stmt(init, scope)?;
        //         }
        //         self.emit(&format!("{}:", start_label));
        //         if let Some(cond) = condition {
        //             self.gen_expr(cond, scope)?;
        //             self.emit(&format!("jz {}", end_label));
        //         }
        //         self.gen_stmts(body, scope)?;
        //         self.emit(&format!("{}:", cont_label));
        //         if let Some(upd) = update {
        //             self.gen_stmt(upd, scope)?;
        //         }
        //         self.emit(&format!("jmp {}", start_label));
        //         self.emit(&format!("{}:", end_label));

        //         scope.loop_stack.pop();
        //         scope.pop();
        //     }
        //     Stmt::Return(expr) => {
        //         if scope.is_top_level {
        //             match expr {
        //                 Some(Expr::IntLit(n)) if *n >= 0 && *n <= 255 => {
        //                     self.emit(&format!("halt {}", n));
        //                 }
        //                 Some(e) => {
        //                     self.gen_expr(e, scope)?;
        //                     self.emit("pop");
        //                     self.emit("halt 0");
        //                 }
        //                 None => {
        //                     self.emit("halt 0");
        //                 }
        //             }
        //         } else {
        //             match expr {
        //                 Some(e) => {
        //                     self.gen_expr(e, scope)?;
        //                     self.emit("ret");
        //                 }
        //                 None => {
        //                     self.emit("const null");
        //                     self.emit("ret");
        //                 }
        //             }
        //         }
        //     }
        //     Stmt::Break => {
        //         let label = scope.loop_stack.last()
        //             .ok_or_else(|| "'break' outside of loop".to_string())?
        //             .1.clone();
        //         self.emit(&format!("jmp {}", label));
        //     }
        //     Stmt::Continue => {
        //         let label = scope.loop_stack.last()
        //             .ok_or_else(|| "'continue' outside of loop".to_string())?
        //             .0.clone();
        //         self.emit(&format!("jmp {}", label));
        //     }
        //     Stmt::ExprStmt(expr) => {
        //         self.gen_expr(expr, scope)?;
        //         self.emit("pop");
        //     }
        //     Stmt::FnDecl { .. } => {
        //         return Err("Function declarations are only allowed at the top level".to_string());
        //     }
        //     Stmt::Try {
        //         try_block,
        //         catch_block,
        //         finally_block,
        //     } => {
        //         let catch_label = self.new_label("try_catch_");
        //         let end_label = self.new_label("try_end_");
                
        //         // Setup exception handler to jump to catch block
        //         self.emit(&format!("try {}", catch_label));
                
        //         // Generate try block
        //         scope.push();
        //         self.gen_stmts(try_block, scope)?;
        //         scope.pop();
                
        //         // Pop the handler after successful try
        //         self.emit("catch_pop");
        //         self.emit("pop"); // discard the exception message
        //         self.emit(&format!("jmp {}", end_label));
                
        //         // Catch block
        //         if let Some((var_name, catch_stmts)) = catch_block {
        //             self.emit(&format!("{}:", catch_label));
        //             self.emit("catch_pop"); // get exception as string
        //             scope.push();
        //             let slot = scope.declare(&var_name, false)?;
        //             self.emit(&format!("store {}", slot));
        //             self.gen_stmts(catch_stmts, scope)?;
        //             scope.pop();
        //             self.emit(&format!("jmp {}", end_label));
        //         } else {
        //             self.emit(&format!("{}:", catch_label));
        //             self.emit("catch_pop");
        //             self.emit("pop");
        //             self.emit(&format!("jmp {}", end_label));
        //         }
                
        //         // Finally block (always executes)
        //         self.emit(&format!("{}:", end_label));
        //         if let Some(finally_stmts) = finally_block {
        //             scope.push();
        //             self.gen_stmts(finally_stmts, scope)?;
        //             scope.pop();
        //         }
        //     }
        //     Stmt::Throw(expr) => {
        //         self.gen_expr(expr, scope)?;
        //         self.emit("throw");
        //     }
        // }
        Ok(())
    }

    fn gen_expr(&mut self, expr: &Expr, mut scope: Option<&mut Scope>) -> Result<(), String> {
        // match expr {
        //     Expr::IntLit(n) => self.emit(&format!("const {}", n)),
        //     Expr::FloatLit(f) => {
        //         let s = f.to_string();
        //         if s.contains('.') { self.emit(&format!("const {}", s)); }
        //         else { self.emit(&format!("const {}.0", s)); }
        //     }
        //     Expr::StringLit(s) => self.emit(&format!("const \"{}\"", escape_string(s))),
        //     Expr::CharLit(c) => self.emit(&format!("const '{}'", escape_char(*c))),
        //     Expr::NullLit => self.emit("const null"),
        //     Expr::Ident(name) => {
        //         let info = scope.lookup(name)
        //             .ok_or_else(|| format!("Undefined variable '{}'", name))?;
        //         if info.is_global {
        //             self.emit(&format!("gload \"{}\"", escape_string(name)));
        //         } else {
        //             self.emit(&format!("load {}", info.slot));
        //         }
        //     }
        //     Expr::Binary { op, left, right } => {
        //         match op {
        //             BinOp::Add => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("add"); }
        //             BinOp::Sub => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("sub"); }
        //             BinOp::Mul => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("mul"); }
        //             BinOp::Div => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("div"); }
        //             BinOp::Eq => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("eq"); }
        //             BinOp::NotEq => {
        //                 self.gen_expr(left, scope)?; self.gen_expr(right, scope)?;
        //                 self.emit("eq"); self.emit("const 0"); self.emit("eq");
        //             }
        //             BinOp::Lt => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("lt"); }
        //             BinOp::Gt => {
        //                 // a > b  ≡  b < a
        //                 self.gen_expr(right, scope)?; self.gen_expr(left, scope)?; self.emit("lt");
        //             }
        //             BinOp::GtEq => {
        //                 // a >= b  ≡  NOT (a < b)
        //                 self.gen_expr(left, scope)?; self.gen_expr(right, scope)?;
        //                 self.emit("lt"); self.emit("const 0"); self.emit("eq");
        //             }
        //             BinOp::LtEq => {
        //                 // a <= b  ≡  NOT (b < a)
        //                 self.gen_expr(right, scope)?; self.gen_expr(left, scope)?;
        //                 self.emit("lt"); self.emit("const 0"); self.emit("eq");
        //             }
        //             BinOp::BitAnd => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("and"); }
        //             BinOp::BitOr => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("or"); }
        //             BinOp::BitXor => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("xor"); }
        //             BinOp::Shl => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("shl"); }
        //             BinOp::Shr => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("shr"); }
        //             BinOp::And => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("and"); }
        //             BinOp::Or => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("or"); }
        //             BinOp::Not => { self.gen_expr(left, scope)?; self.gen_expr(right, scope)?; self.emit("xor"); }
        //         }
        //     }
        //     Expr::Unary { op, operand } => {
        //         match op {
        //             UnOp::Neg => {
        //                 self.emit("const 0");
        //                 self.gen_expr(operand, scope)?;
        //                 self.emit("sub");
        //             }
        //             UnOp::BitNot => {
        //                 self.gen_expr(operand, scope)?;
        //                 self.emit("not");
        //             }
        //             UnOp::Not => {
        //                 self.gen_expr(operand, scope)?;
        //                 self.emit("const 0");
        //                 self.emit("eq");
        //             }
        //         }
        //     }
        //     Expr::Call { name, args } => {
        //         let expected = self.functions.get(name)
        //             .ok_or_else(|| format!("Undefined function '{}'", name))?;
        //         if args.len() != *expected {
        //             return Err(format!("Function '{}' expects {} args, got {}", name, expected, args.len()));
        //         }
        //         for arg in args {
        //             self.gen_expr(arg, scope)?;
        //         }
        //         self.emit(&format!("call __fn_{} {}", name, args.len()));
        //     }
        //     Expr::ObjectLit(fields) => {
        //         self.emit("newobj");
        //         for (key, value) in fields {
        //             self.emit("dup");
        //             self.emit(&format!("const \"{}\"", escape_string(key)));
        //             self.gen_expr(value, scope)?;
        //             self.emit("setattr");
        //         }
        //     }
        //     Expr::FieldAccess { object, field } => {
        //         self.gen_expr(object, scope)?;
        //         self.emit(&format!("const \"{}\"", escape_string(field)));
        //         self.emit("getattr");
        //     }
        //     FnExpr { name, params, body } => {
        //         let fn_label = self.new_label("lambda_");
        //         self.emit(&format!("jmp {}", fn_label));
        //         let mut fs = Scope::with_params(params, Some(scope));
        //         self.emit(&format!("{}:", fn_label));
        //         self.gen_stmts(body, &mut fs)?;
        //         self.emit("const null");
        //         self.emit("ret");
        //     }
        // }
        Ok(())
    }
}

fn escape_string(s: &str) -> String {
    let mut r = String::new();
    for c in s.chars() {
        match c {
            '\n' => r.push_str("\\n"),
            '\r' => r.push_str("\\r"),
            '\t' => r.push_str("\\t"),
            '\\' => r.push_str("\\\\"),
            '"' => r.push_str("\\\""),
            '\'' => r.push_str("\\'"),
            c => r.push(c),
        }
    }
    r
}

fn escape_char(c: char) -> String {
    match c {
        '\n' => "\\n".to_string(),
        '\r' => "\\r".to_string(),
        '\t' => "\\t".to_string(),
        '\\' => "\\\\".to_string(),
        '\'' => "\\'".to_string(),
        '"' => "\\\"".to_string(),
        c => c.to_string(),
    }
}

// ===== Public API =====

pub fn compile_file(path: &str) -> Result<String, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read file '{}': {}", path, e))?;
    compile(&source)
}

pub fn compile(source: &str) -> Result<String, String> {
    let mut lexer = Lexer::new(source);
    let tokens = lexer.tokenize()?;
    let mut parser = Parser::new(tokens);
    let program = parser.parse_program()?;
    let mut codegen = CodeGen::new();
    // codegen.generate(program)

    Err("Not implemented".to_owned())
}

/// Extract function metadata from assembly code
/// Returns a vector of (function_name, line_number) tuples
pub fn extract_function_metadata(assembly: &str) -> Vec<(String, usize)> {
    let mut functions: Vec<(String, usize)> = Vec::new();
    
    for (line_idx, line) in assembly.lines().enumerate() {
        let trimmed = line.trim();
        // Look for labels like __fn_name: and extract the function name
        if trimmed.starts_with("__fn_") && trimmed.ends_with(':') {
            let label = &trimmed[..trimmed.len() - 1];  // Remove trailing ':'
            if let Some(fn_name) = label.strip_prefix("__fn_") {
                functions.push((fn_name.to_string(), line_idx));
            }
        }
    }
    
    functions
}

// ===== Tests =====

#[cfg(test)]
mod tests {
    use super::*;

    fn run_script(source: &str) -> Result<i64, String> {
        let asm = compile(source)?;
        let bytecode = crate::assembler::assemble(&asm)?;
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
            for let i = 1; i <= 5; i = i + 1 {
                sum = sum + i;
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
            for let i = 0; i < 10; i = i + 1 {
                if i == 7 { break; }
                if i < 3 { continue; }
                sum = sum + i;
            }
            // sum = 3 + 4 + 5 + 6 = 18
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
}
