use std::
    fmt::Debug
;

use crate::lexer::Token;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    LogShr,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnOp {
    Neg,
    BitNot,
    Not,
}

#[derive(Debug, Clone)]
pub enum Expr {
    IntLit(i64),
    FloatLit(f64),
    StringLit(String),
    CharLit(char),
    NullLit,
    BoolLit(bool),
    Ident(String),
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Unary {
        op: UnOp,
        operand: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Yr {
        callee: Box<Expr>,
        args: Vec<Expr>,
    }, // similar to call, but async
    Await {
        awaitable: Box<Expr>,
    },
    ObjectLit(Vec<(Expr, Expr)>),
    ArrayLit(Vec<Expr>),
    Lambda {
        name: String,
        params: Vec<String>,
        body: Vec<Stmt>,
    },
    FieldAccess {
        object: Box<Expr>,
        field: String,
    },
    Ternary {
        condition: Box<Expr>,
        then_branch: Box<Expr>,
        else_branch: Box<Expr>,
    },
    IndexAccess {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    /// `a .. b` / `a ..= b` — a first-class, lazily evaluated range object.
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
    },
    ListComp {
        expr: Box<Expr>,
        var: String,
        var2: Option<String>,
        iterable: Box<Expr>,
        condition: Option<Box<Expr>>,
    },
    ObjectComp {
        key: Box<Expr>,
        value: Box<Expr>,
        var: String,
        var2: Option<String>,
        iterable: Box<Expr>,
        condition: Option<Box<Expr>>,
    },
}

/// One pattern of a `match` arm.
///
/// * `Wildcard` — `_`, matches anything, binds nothing.
/// * `Binding`  — a bare identifier, matches anything and binds the subject.
/// * `Literal`  — compared with `==` against the subject (literals, constant
///   paths like `Color.RED`, or any other non-identifier expression).
/// * `Range`    — `a..b` / `a..=b`, matches when the subject lies in the range.
#[derive(Debug, Clone)]
pub enum MatchPattern {
    Wildcard,
    Binding(String),
    Literal(Expr),
    Range {
        start: Expr,
        end: Expr,
        inclusive: bool,
    },
}

/// A single `pattern [, pattern]... [if guard] => body` arm of a `match`.
#[derive(Debug, Clone)]
pub struct MatchArm {
    pub patterns: Vec<MatchPattern>,
    pub guard: Option<Expr>,
    pub body: Vec<Stmt>,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let {
        name: String,
        value: Expr,
        line: usize,
    },
    Const {
        name: String,
        value: Expr,
        line: usize,
    },
    Assign {
        name: String,
        value: Expr,
        line: usize,
    },
    FieldAssign {
        object: Expr,
        field: String,
        value: Expr,
        line: usize,
    },
    IndexAssign {
        object: Expr,
        index: Expr,
        value: Expr,
        line: usize,
    },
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
        iterable: Expr,       // any iterable expression (range, array, string, object)
        body: Vec<Stmt>,
        line: usize,
    },
    Return {
        value: Option<Expr>,
        line: usize,
    },
    Break {
        line: usize,
    },
    Continue {
        line: usize,
    },
    ExprStmt {
        expr: Expr,
        line: usize,
    },
    Block {
        stmts: Vec<Stmt>,
        line: usize,
    },
    FnDecl {
        name: String,
        params: Vec<String>,
        body: Vec<Stmt>,
        line: usize,
        full_name: Option<String>,
    },
    Import {
        names: Vec<String>,
        module: String,
        line: usize,
    },
    ImportModule {
        path: String,
        alias: String,
        line: usize,
    },
    Export {
        name: String,
        params: Vec<String>,
        body: Vec<Stmt>,
        line: usize,
        full_name: Option<String>,
    },
    Try {
        try_block: Vec<Stmt>,
        catch_block: Option<(Option<String>, Vec<Stmt>)>, // variable name and block
        finally_block: Option<Vec<Stmt>>,
        line: usize,
    },
    Throw {
        expr: Expr,
        line: usize,
    },
    /// `match subject { pattern => body, ... }`
    Match {
        value: Expr,
        arms: Vec<MatchArm>,
        line: usize,
    },
    // Yield { line: usize },
}

// ===== Parser =====

#[derive(Debug)]
pub struct Parser {
    tokens: Vec<(Token, usize)>,
    pos: usize,
    fn_level: u32,
    pub lambda_counter: u32,
}

pub const LAMBDA_NAME: &str = "__lambda_@";

impl Parser {
    pub fn new(tokens: Vec<(Token, usize)>) -> Self {
        Parser {
            tokens,
            pos: 0,
            fn_level: 0,
            lambda_counter: 0,
        }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos].0
    }
    fn line(&self) -> usize {
        self.tokens[self.pos].1
    }

    fn advance(&mut self) -> (Token, usize) {
        let t = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        t
    }

    fn peek_expect(&mut self, expected: &Token) -> Result<usize, String> {
        let line = self.line();
        let t = self.peek();
        if t == expected {
            Ok(line)
        } else {
            Err(format!(
                "Expected {:?}, got {:?} on line {}",
                expected, t, line
            ))
        }
    }

    fn expect(&mut self, expected: &Token) -> Result<usize, String> {
        let line = self.line();
        if self.peek() == expected {
            self.advance();
            Ok(line)
        } else {
            Err(format!(
                "Expected {:?}, got {:?} on line {}",
                expected,
                self.peek(),
                line
            ))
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
            if let (Token::Ident(name), _) = self.advance() {
                Ok(name)
            } else {
                unreachable!()
            }
        } else {
            Err(format!(
                "Expected identifier, got {:?} on line {}",
                self.peek(),
                line
            ))
        }
    }

    pub fn parse(&mut self) -> Result<Vec<Stmt>, String> {
        let mut stmts = Vec::new();
        while *self.peek() != Token::Eof {
            stmts.extend(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Vec<Stmt>, String> {
        match self.peek().clone() {
            Token::Fn => Ok(vec![self.parse_fn_decl()?]),
            Token::Export => Ok(vec![self.parse_export()?]),
            Token::Import => Ok(self.parse_import()?),
            Token::Let => self.parse_let(),
            Token::Const => self.parse_const(),
            Token::If => Ok(vec![self.parse_if()?]),
            Token::For => Ok(vec![self.parse_for()?]),
            Token::Return => Ok(vec![self.parse_return()?]),
            Token::Try => Ok(vec![self.parse_try()?]),
            Token::Match => Ok(vec![self.parse_match()?]),
            Token::Break => {
                let line = self.line();
                self.advance();
                self.skip_semi();
                Ok(vec![Stmt::Break { line }])
            }
            Token::Continue => {
                let line = self.line();
                self.advance();
                self.skip_semi();
                Ok(vec![Stmt::Continue { line }])
            }
            Token::Throw => Ok(vec![self.parse_throw()?]),
            _ => Ok({
                let p = self.pos;
                vec![
                    self.parse_assign_or_expr_stmt(true)
                        .or_else(|_| -> Result<Stmt, String> {
                            self.pos = p;
                            Ok(Stmt::Block {
                                stmts: self.parse_block()?,
                                line: self.line(),
                            })
                        })?,
                ]
            }),
        }
    }

    fn parse_throw(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume throw
        let expr = self.parse_expr()?;
        self.skip_semi();
        Ok(Stmt::Throw { expr, line })
    }

    fn parse_fn_body<F, R>(&mut self, p: F) -> Result<R, String>
    where
        F: FnOnce(&mut Self) -> Result<R, String>,
    {
        self.fn_level += 1;
        let saved_lambda_counter = self.lambda_counter;
        self.lambda_counter = 0; // reset lambda counter for each function
        let r = p(self);
        self.lambda_counter = saved_lambda_counter;
        self.fn_level -= 1;
        r
    }

    fn parse_fn_params_body(&mut self) -> Result<(Vec<String>, Vec<Stmt>), String> {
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

        let body = self.parse_fn_body(|p| p.parse_block())?;
        Ok((params, body))
    }

    fn parse_fn_decl(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume fn
        let name = self.expect_ident()?;
        let (params, body) = self.parse_fn_params_body()?;
        Ok(Stmt::FnDecl {
            name,
            params,
            body,
            line,
            full_name: None,
        })
    }

    fn parse_export(&mut self) -> Result<Stmt, String> {
        if self.fn_level > 0 {
            return Err("export is only allowed at the module level".to_string());
        }
        self.advance(); // consume export
        // TODO: support const & variable export?
        self.peek_expect(&Token::Fn)?;
        match self.parse_fn_decl()? {
            Stmt::FnDecl {
                name,
                params,
                body,
                line,
                full_name,
            } => Ok(Stmt::Export {
                name,
                params,
                body,
                line,
                full_name,
            }),
            _ => unreachable!(),
        }
    }

    fn parse_import(&mut self) -> Result<Vec<Stmt>, String> {
        let line = self.line();
        self.advance(); // consume `import`

        let mut imports = Vec::new();
        loop {
            if matches!(self.peek(), Token::StringLit(_)) {
                // Peek ahead: if followed by `as`, it's module-as import.
                let path = if let (Token::StringLit(s), _) = self.advance() {
                    s
                } else {
                    unreachable!()
                };
                if *self.peek() == Token::As {
                    self.advance(); // consume `as`
                    let alias = self.expect_ident()?;
                    imports.push(Stmt::ImportModule { path, alias, line });
                    if matches!(self.peek(), Token::Comma) {
                        self.advance();
                        continue;
                    }
                    self.skip_semi();
                    // return Ok(Stmt::ImportModule { path, alias, line });
                } else {
                    return Err(format!(
                        "Expected 'as' after module path on line {}",
                        self.line()
                    ));
                }
            } else if matches!(self.peek(), Token::Ident(_)) {
                let (Token::Ident(n), _) = self.advance() else {
                    unreachable!()
                };
                let mut mn = n.clone();
                let mut alias = n.clone();
                while *self.peek() == Token::Dot {
                    self.advance();
                    if matches!(self.peek(), Token::Ident(_)) {
                        let (Token::Ident(p), _) = self.advance() else {
                            unreachable!()
                        };
                        mn.push('.');
                        mn.push_str(&p);
                        alias = p;
                    }
                }
                if *self.peek() == Token::As {
                    self.advance(); // consume `as`
                    alias = self.expect_ident()?;
                }
                imports.push(Stmt::ImportModule {
                    path: mn.clone(),
                    alias,
                    line,
                });
                if matches!(self.peek(), Token::Comma) {
                    self.advance();
                    continue;
                }
                self.skip_semi();
            }
            if !imports.is_empty() {
                return Ok(imports);
            }
            break;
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
            return Err(format!(
                "Expected 'from' after import names, got '{}' on line {}",
                from_name,
                self.line()
            ));
        }
        let module = match self.peek() {
            Token::Ident(_) => {
                if let (Token::Ident(m), _) = self.advance() {
                    m
                } else {
                    unreachable!()
                }
            }
            Token::StringLit(_) => {
                if let (Token::StringLit(m), _) = self.advance() {
                    m
                } else {
                    unreachable!()
                }
            }
            _ => {
                return Err(format!(
                    "Expected module name after 'from', got {:?} on line {}",
                    self.peek(),
                    self.line()
                ));
            }
        };
        self.skip_semi();
        Ok(vec![Stmt::Import {
            names,
            module,
            line,
        }])
    }

    fn parse_let(&mut self) -> Result<Vec<Stmt>, String> {
        let let_line = self.line();
        self.advance(); // consume let
        let mut stmts = Vec::new();
        loop {
            let name = self.expect_ident()?;
            self.expect(&Token::Eq)?;
            let value = self.parse_expr()?;
            stmts.push(Stmt::Let {
                name,
                value,
                line: let_line,
            });
            if *self.peek() != Token::Comma {
                break;
            }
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
            stmts.push(Stmt::Const {
                name,
                value,
                line: const_line,
            });
            if *self.peek() != Token::Comma {
                break;
            }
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
        Ok(Stmt::If {
            condition,
            then_block,
            else_if_blocks,
            else_block,
            line,
        })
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
                iterable: Expr::NullLit,
                body,
                line: for_line,
            });
        }

        let var = self.expect_ident()?;

        // Check for `k, v in` (two loop variables)
        let var2 = if *self.peek() == Token::Comma {
            self.advance(); // consume comma
            Some(self.expect_ident()?)
        } else {
            None
        };

        // expect "in"
        let in_name = self.expect_ident()?;
        if in_name != "in" {
            return Err(format!(
                "Expected 'in' after loop variable, got '{}' on line {}",
                in_name,
                self.line()
            ));
        }

        // The iterable is any expression producing a first-class iterable:
        // a range (`0..10`, `0..=10`, possibly `.rev()`ed), an array, a
        // string, or an object (`for k, v in obj`).
        let iterable = self.parse_expr()?;

        let body = if *self.peek() == Token::LBrace {
            self.parse_block()?
        } else {
            // single statement loop body
            self.parse_stmt()?
        };
        Ok(Stmt::For {
            var,
            var2,
            iterable,
            body,
            line: for_line,
        })
    }

    fn parse_return(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume return
        if *self.peek() == Token::Semicolon {
            self.advance();
            Ok(Stmt::Return { value: None, line })
        } else {
            let p = self.pos;
            let r = self.parse_expr();
            if let Ok(e) = r {
                self.skip_semi();
                Ok(Stmt::Return {
                    value: Some(e),
                    line,
                })
            } else {
                self.pos = p;
                Ok(Stmt::Return { value: None, line })
            }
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
            let mut err_name = None;
            if *self.peek() == Token::LParen {
                self.expect(&Token::LParen)?;
                let var_name = self.expect_ident()?;
                err_name = Some(var_name);
                self.expect(&Token::RParen)?;
            }
            let block = self.parse_block()?;
            catch_block = Some((err_name, block));
        }

        // Parse optional finally block
        if *self.peek() == Token::Finally {
            self.advance(); // consume finally
            finally_block = Some(self.parse_block()?);
        }

        if catch_block.is_none() && finally_block.is_none() {
            return Err(format!(
                "try block must have catch or finally on line {}",
                self.line()
            ));
        }

        Ok(Stmt::Try {
            try_block,
            catch_block,
            finally_block,
            line: try_line,
        })
    }

    /// Parse a `match` statement:
    ///
    /// ```text
    /// match subject {
    ///     1        => { ... }          // literal
    ///     2, 3     => { ... }          // several patterns for one arm
    ///     0..=9    => { ... }          // range pattern
    ///     n if n > 10 => { ... }       // binding + guard
    ///     _        => { ... }          // wildcard
    /// }
    /// ```
    ///
    /// Arms are separated by newlines, commas or semicolons; a trailing
    /// separator is allowed. The arm bodies are compiled in order and the first
    /// matching arm runs; if no arm matches, execution simply continues after
    /// the `match`.
    fn parse_match(&mut self) -> Result<Stmt, String> {
        let line = self.line();
        self.advance(); // consume `match`
        let value = self.parse_expr()?;
        self.expect(&Token::LBrace)?;

        let mut arms = Vec::new();
        while *self.peek() != Token::RBrace {
            if *self.peek() == Token::Eof {
                return Err(format!(
                    "Unterminated match, expected '}}' on line {}",
                    self.line()
                ));
            }
            arms.push(self.parse_match_arm()?);
        }
        self.expect(&Token::RBrace)?;
        Ok(Stmt::Match { value, arms, line })
    }

    fn parse_match_arm(&mut self) -> Result<MatchArm, String> {
        let line = self.line();
        let mut patterns = vec![self.parse_match_pattern()?];
        // `|` or `,` separates alternative patterns of the same arm.
        while matches!(self.peek(), Token::Pipe | Token::Comma) {
            self.advance();
            patterns.push(self.parse_match_pattern()?);
        }

        let guard = if *self.peek() == Token::If {
            self.advance(); // consume `if`
            Some(self.parse_expr()?)
        } else {
            None
        };

        self.expect(&Token::Arrow)?;
        let body = self.parse_stmt_or_block()?;

        // Optional arm separator.
        if matches!(self.peek(), Token::Comma | Token::Semicolon) {
            self.advance();
        }

        Ok(MatchArm {
            patterns,
            guard,
            body,
            line,
        })
    }

    /// Parse a single pattern. Uses a precedence level below `|` so that `|`
    /// (and `,`) keep acting as pattern separators rather than bit-or.
    fn parse_match_pattern(&mut self) -> Result<MatchPattern, String> {
        let start = self.parse_bitand()?;

        if matches!(self.peek(), Token::DotDot | Token::DotDotEq) {
            let inclusive = *self.peek() == Token::DotDotEq;
            self.advance(); // consume `..` or `..=`
            let end = self.parse_bitand()?;
            return Ok(MatchPattern::Range {
                start,
                end,
                inclusive,
            });
        }

        match start {
            Expr::Ident(name) if name == "_" => Ok(MatchPattern::Wildcard),
            Expr::Ident(name) => Ok(MatchPattern::Binding(name)),
            other => Ok(MatchPattern::Literal(other)),
        }
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, String> {
        self.expect(&Token::LBrace)?;
        let mut stmts = Vec::new();
        while *self.peek() != Token::RBrace {
            if *self.peek() == Token::Eof {
                return Err(format!(
                    "Unterminated block, expected '}}' on line {}",
                    self.line()
                ));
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
            Token::Eq => {
                self.advance();
                Some(None)
            }
            Token::PlusEq => {
                self.advance();
                Some(Some(BinOp::Add))
            }
            Token::MinusEq => {
                self.advance();
                Some(Some(BinOp::Sub))
            }
            Token::StarEq => {
                self.advance();
                Some(Some(BinOp::Mul))
            }
            Token::SlashEq => {
                self.advance();
                Some(Some(BinOp::Div))
            }
            Token::AmpEq => {
                self.advance();
                Some(Some(BinOp::BitAnd))
            }
            Token::PipeEq => {
                self.advance();
                Some(Some(BinOp::BitOr))
            }
            Token::CaretEq => {
                self.advance();
                Some(Some(BinOp::BitXor))
            }
            Token::LtLtEq => {
                self.advance();
                Some(Some(BinOp::Shl))
            }
            Token::GtGtEq => {
                self.advance();
                Some(Some(BinOp::Shr))
            }
            Token::PercentEq => {
                self.advance();
                Some(Some(BinOp::Mod))
            }
            _ => None,
        };

        match assign_op {
            Some(None) => {
                // plain `=`
                let value = self.parse_expr()?;
                if expect_semi {
                    self.skip_semi();
                }
                match expr {
                    Expr::Ident(name) => Ok(Stmt::Assign { name, value, line }),
                    Expr::FieldAccess { object, field } => Ok(Stmt::FieldAssign {
                        object: *object,
                        field,
                        value,
                        line,
                    }),
                    Expr::IndexAccess { object, index } => Ok(Stmt::IndexAssign {
                        object: *object,
                        index: *index,
                        value,
                        line,
                    }),
                    _ => Err(format!("Invalid assignment target on line {}", self.line())),
                }
            }
            Some(Some(binop)) => {
                // compound like `+=` — desugar: x += v  →  x = x + v
                let value = self.parse_expr()?;
                if expect_semi {
                    self.skip_semi();
                }
                match expr {
                    Expr::Ident(name) => {
                        let desugared = Expr::Binary {
                            op: binop,
                            left: Box::new(Expr::Ident(name.clone())),
                            right: Box::new(value),
                        };
                        Ok(Stmt::Assign {
                            name,
                            value: desugared,
                            line,
                        })
                    }
                    Expr::FieldAccess { object, field } => {
                        let desugared = Expr::Binary {
                            op: binop,
                            left: Box::new(Expr::FieldAccess {
                                object: object.clone(),
                                field: field.clone(),
                            }),
                            right: Box::new(value),
                        };
                        Ok(Stmt::FieldAssign {
                            object: *object,
                            field,
                            value: desugared,
                            line,
                        })
                    }
                    _ => Err(format!("Invalid assignment target on line {}", self.line())),
                }
            }
            None => {
                // no assignment — it's an expression statement
                if expect_semi {
                    self.skip_semi();
                }
                Ok(Stmt::ExprStmt { expr, line })
            }
        }
    }

    // ---- Expression Parsing (Precedence Climbing) ----

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.parse_range()
    }

    /// Range: `a .. b` (exclusive) or `a ..= b` (inclusive). Left-associative
    /// and binds looser than `||`, so `.rev()` requires parentheses:
    /// `(0..10).rev()`.
    fn parse_range(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_ternary()?;
        while matches!(self.peek(), Token::DotDot | Token::DotDotEq) {
            let inclusive = *self.peek() == Token::DotDotEq;
            self.advance(); // consume .. or ..=
            let right = self.parse_ternary()?;
            left = Expr::Range {
                start: Box::new(left),
                end: Box::new(right),
                inclusive,
            };
        }
        Ok(left)
    }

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
            left = Expr::Binary {
                op: BinOp::Or,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitor()?;
        while *self.peek() == Token::And {
            self.advance();
            let right = self.parse_bitor()?;
            left = Expr::Binary {
                op: BinOp::And,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_bitor(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitxor()?;
        while *self.peek() == Token::Pipe {
            self.advance();
            let right = self.parse_bitxor()?;
            left = Expr::Binary {
                op: BinOp::BitOr,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_bitxor(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_bitand()?;
        while *self.peek() == Token::Caret {
            self.advance();
            let right = self.parse_bitand()?;
            left = Expr::Binary {
                op: BinOp::BitXor,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_bitand(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_equality()?;
        while *self.peek() == Token::Amp {
            self.advance();
            let right = self.parse_equality()?;
            left = Expr::Binary {
                op: BinOp::BitAnd,
                left: Box::new(left),
                right: Box::new(right),
            };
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
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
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
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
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
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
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
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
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
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        match self.peek() {
            Token::Yr => {
                self.advance();
                let operand = self.parse_unary()?;
                match operand {
                    Expr::Call { callee, args } => Ok(Expr::Yr { callee, args }),
                    _ => Err(format!(
                        "yr must be followed by a function call, line: {}",
                        self.line()
                    )),
                }
            }

            Token::Await => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Await {
                    awaitable: Box::new(operand),
                })
            }

            Token::Minus => {
                self.advance();
                let operand = self.parse_unary()?;
                // Constant fold negative literals
                match operand {
                    Expr::IntLit(n) => Ok(Expr::IntLit(-n)),
                    Expr::FloatLit(f) => Ok(Expr::FloatLit(-f)),
                    _ => Ok(Expr::Unary {
                        op: UnOp::Neg,
                        operand: Box::new(operand),
                    }),
                }
            }
            Token::Tilde => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary {
                    op: UnOp::BitNot,
                    operand: Box::new(operand),
                })
            }
            Token::Not => {
                self.advance();
                let operand = self.parse_unary()?;
                Ok(Expr::Unary {
                    op: UnOp::Not,
                    operand: Box::new(operand),
                })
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
                    expr = Expr::FieldAccess {
                        object: Box::new(expr),
                        field,
                    };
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
                    expr = Expr::Call {
                        callee: Box::new(expr),
                        args,
                    };
                }
                Token::LBracket => {
                    self.advance(); // consume [
                    let index = self.parse_expr()?;
                    self.expect(&Token::RBracket)?;
                    expr = Expr::IndexAccess {
                        object: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn next_lambda_name(&mut self) -> String {
        let name = LAMBDA_NAME.to_owned() + &self.lambda_counter.to_string();
        self.lambda_counter += 1;
        name
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        let line = self.line();
        match self.peek().clone() {
            Token::Integer(n) => {
                self.advance();
                Ok(Expr::IntLit(n))
            }
            Token::Float(f) => {
                self.advance();
                Ok(Expr::FloatLit(f))
            }
            Token::StringLit(s) => {
                self.advance();
                Ok(Expr::StringLit(s))
            }
            Token::CharLit(c) => {
                self.advance();
                Ok(Expr::CharLit(c))
            }
            Token::Null => {
                self.advance();
                Ok(Expr::NullLit)
            }
            Token::BoolLit(b) => {
                self.advance();
                Ok(Expr::BoolLit(b))
            }
            Token::Ident(name) => {
                self.advance();
                Ok(Expr::Ident(name))
            }
            Token::Fn => {
                self.advance(); // consume fn
                let (params, body) = self.parse_fn_params_body()?;
                let name = self.next_lambda_name();
                Ok(Expr::Lambda { name, params, body })
            }
            Token::Pipe | Token::Or => { // lambda
                let t = self.peek().clone();
                let mut params = Vec::new();
                let err = |t: &Token| Err(format!(
                    "Unexpected token {:?} on line {}",
                    t,
                    line
                ));
                if matches!(t, Token::Pipe) {
                    self.advance(); // consume |
                    if matches!(self.peek(), Token::Ident(_)) || *self.peek() == Token::Pipe {
                        if *self.peek() != Token::Pipe {
                            // Try to parse comma-separated idents.
                            loop {
                                match self.peek() {
                                    Token::Ident(_) => {
                                        if let Token::Ident(p) = self.advance().0 {
                                            params.push(p);
                                        } else {
                                            return err(self.peek());
                                        }
                                        if *self.peek() == Token::Comma {
                                            self.advance();
                                            continue;
                                        }
                                        break;
                                    }
                                    _ => {
                                        return err(self.peek());
                                    }
                                }
                            }
                        }
                    }
                }
                if t == Token::Or || *self.peek() == Token::Pipe {
                    self.advance();
                    let body = self.parse_fn_body(|p| {
                        let pos = p.pos;
                        let expr = p.parse_expr();
                        if expr.is_err() {
                            p.pos = pos; // reset the pos
                            p.parse_block()
                        } else {
                            let line = p.line();
                            Ok(vec![Stmt::Return {
                                value: Some(expr.unwrap()),
                                line,
                            }])
                        }

                    })?;
                    let name = self.next_lambda_name();
                    return Ok(Expr::Lambda { name, params, body });
                }
                return err(self.peek());
            }
            Token::LParen => {
                self.advance(); // consume (
                // Parse as parenthesized expression.
                let expr = self.parse_expr()?;
                self.expect(&Token::RParen)?;
                Ok(expr)
            }
            Token::LBrace => self.parse_object_lit(),
            Token::LBracket => self.parse_array_lit(),
            _ => Err(format!(
                "Unexpected token {:?} on line {}",
                self.peek(),
                line
            )),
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
        let first_key = self.parse_expr()?;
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
                return Err(format!(
                    "Expected 'in' after loop variable, got '{}' on line {}",
                    in_name,
                    self.line()
                ));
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
                key: Box::new(first_key),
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
                if *self.peek() == Token::RBrace {
                    break;
                } // trailing comma
                let key = self.parse_expr()?;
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
                return Err(format!(
                    "Expected 'in' after loop variable, got '{}' on line {}",
                    in_name,
                    self.line()
                ));
            }
            // The iterable is any expression that evaluates to an iterable:
            // a range (`0..10`, `0..=10`, possibly `.rev()`ed), an array, a
            // string, or an object.
            let iterable = self.parse_expr()?;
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
            })
        } else {
            // Regular array literal
            let mut elems = vec![first];
            while *self.peek() == Token::Comma {
                self.advance();
                if *self.peek() == Token::RBracket {
                    break;
                } // trailing comma
                elems.push(self.parse_expr()?);
            }
            self.expect(&Token::RBracket)?;
            Ok(Expr::ArrayLit(elems))
        }
    }
}
