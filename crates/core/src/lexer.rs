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
    Import, Export, As, Yr, Await, Match,
    // Operators
    Plus, Minus, Star, Slash, Percent,
    Eq, EqEq, BangEq,
    Lt, LtEq, Gt, GtEq,
    Amp, Pipe, Caret, Tilde,
    LtLt, GtGt, GtGtGt,
    And, Or, Not,
    PlusEq, MinusEq, StarEq, SlashEq, PercentEq,
    AmpEq, PipeEq, CaretEq, LtLtEq, GtGtEq,
    DotDot, DotDotEq, Arrow, Question,
    // Delimiters
    LParen, RParen, LBrace, RBrace,
    LBracket, RBracket,
    Comma, Semicolon, Dot, Colon,
    // End
    Eof,
}

// ===== Lexer =====

pub struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize
}

impl Lexer {
    pub fn new(source: &str) -> Self {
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

    pub fn tokenize(&mut self) -> Result<Vec<(Token, usize)>, String> {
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
                    if self.peek() == Some('.') {
                        self.advance();
                        if self.peek() == Some('=') {
                            self.advance();
                            Token::DotDotEq
                        } else {
                            Token::DotDot
                        }
                    } else {
                        Token::Dot
                    }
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
                        "as" => Token::As,
                        "true" => Token::BoolLit(true), "false" => Token::BoolLit(false),
                        "yr" => Token::Yr, "await" => Token::Await,
                        "match" => Token::Match,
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
        } else if self.peek() == Some('0') && self.pos + 1 < self.chars.len()
            && (self.chars[self.pos + 1] == 'b' || self.chars[self.pos + 1] == 'B')
        {
            self.advance(); self.advance(); // consume 0x
            while let Some(c) = self.peek() {
                if c == '0' || c == '1' { num.push(self.advance()); } else { break; }
            }
            let val = u64::from_str_radix(&num, 2)
                .map_err(|e| format!("Invalid binary '0x{}': {}", num, e))?;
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