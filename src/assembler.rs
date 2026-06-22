use std::collections::HashMap;

#[derive(Debug)]
enum Statement {
    Instruction {
        name: String,
        args: Vec<String>,
        line_num: usize,
    },
}

pub fn assemble(source: &str) -> Result<Vec<u8>, String> {
    let mut labels = HashMap::new();
    let mut current_offset = 0;
    let mut statements = Vec::new();

    // Pass 1: Parse structure, compute offsets, and record labels
    for (line_idx, line) in source.lines().enumerate() {
        let line_num = line_idx + 1;
        
        // Strip comments (find first occurrence of either ';' or '#')
        let cleaned = match (line.find(';'), line.find('#')) {
            (Some(i1), Some(i2)) => &line[..std::cmp::min(i1, i2)],
            (Some(i1), None) => &line[..i1],
            (None, Some(i2)) => &line[..i2],
            (None, None) => line,
        };

        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            continue;
        }

        if cleaned.ends_with(':') {
            let label_name = cleaned[..cleaned.len() - 1].trim().to_string();
            if label_name.is_empty() {
                return Err(format!("Empty label name on line {}", line_num));
            }
            if labels.contains_key(&label_name) {
                return Err(format!("Duplicate label '{}' on line {}", label_name, line_num));
            }
            labels.insert(label_name, current_offset);
        } else {
            // Parse instruction and args
            // String literals might contain spaces, so simple split_whitespace won't work if they contain spaces.
            // Let's implement a quick token splitter that respects quotes and char literals!
            let args = tokenize_line(cleaned, line_num)?;
            if args.is_empty() {
                continue;
            }
            let name = args[0].to_lowercase();
            let inst_args = args[1..].to_vec();

            // Calculate byte size of this instruction
            let size = match name.as_str() {
                "nop" | "pop" | "add" | "sub" | "mul" | "div" | "eq" | "lt" | "ret" | "dup" |
                "newobj" | "getattr" | "setattr" | "and" | "or" | "xor" | "not" | "shl" | "shr" => {
                    if !inst_args.is_empty() {
                        return Err(format!("'{}' expects no arguments, got {} on line {}", name, inst_args.len(), line_num));
                    }
                    1
                }
                "halt" => {
                    if inst_args.len() > 1 {
                        return Err(format!("'halt' expects at most 1 argument, got {} on line {}", inst_args.len(), line_num));
                    }
                    2
                }
                "const" => {
                    if inst_args.len() != 1 {
                        return Err(format!("'const' expects 1 argument, got {} on line {}", inst_args.len(), line_num));
                    }
                    get_const_size(&inst_args[0])?
                }
                "load" | "store" => {
                    if inst_args.len() != 1 {
                        return Err(format!("'{}' expects 1 argument, got {} on line {}", name, inst_args.len(), line_num));
                    }
                    5
                }
                "jz" | "jmp" => {
                    if inst_args.len() != 1 {
                        return Err(format!("'{}' expects 1 argument (label), got {} on line {}", name, inst_args.len(), line_num));
                    }
                    9
                }
                "call" => {
                    if inst_args.len() != 2 {
                        return Err(format!("'call' expects 2 arguments (label, num_args), got {} on line {}", inst_args.len(), line_num));
                    }
                    13
                }
                _ => return Err(format!("Unknown instruction '{}' on line {}", name, line_num)),
            };

            statements.push(Statement::Instruction {
                name,
                args: inst_args,
                line_num,
            });
            current_offset += size;
        }
    }

    // Pass 2: Output bytecode, resolving labels
    let mut bytecode = Vec::new();

    for stmt in statements {
        match stmt {
            Statement::Instruction { name, args, line_num } => {
                match name.as_str() {
                    "nop" => bytecode.push(0x00),
                    "pop" => bytecode.push(0x04),
                    "add" => bytecode.push(0x05),
                    "sub" => bytecode.push(0x06),
                    "mul" => bytecode.push(0x07),
                    "div" => bytecode.push(0x08),
                    "eq" => bytecode.push(0x09),
                    "lt" => bytecode.push(0x0A),
                    "ret" => bytecode.push(0x0C),
                    "halt" => {
                        let exit_code = if args.is_empty() {
                            0
                        } else {
                            let parsed = parse_int(&args[0])
                                .map_err(|e| format!("Failed to parse exit code '{}' on line {}: {}", args[0], line_num, e))?;
                            if !(0..=255).contains(&parsed) {
                                return Err(format!("Exit code '{}' must be in range 0..255 on line {}", args[0], line_num));
                            }
                            parsed as u8
                        };
                        bytecode.push(0x0F);
                        bytecode.push(exit_code);
                    }
                    "dup" => bytecode.push(0x10),
                    "newobj" => bytecode.push(0x11),
                    "getattr" => bytecode.push(0x12),
                    "setattr" => bytecode.push(0x13),
                    "and" => bytecode.push(0x14),
                    "or" => bytecode.push(0x15),
                    "xor" => bytecode.push(0x16),
                    "not" => bytecode.push(0x17),
                    "shl" => bytecode.push(0x18),
                    "shr" => bytecode.push(0x19),
                    "const" => {
                        let arg = &args[0];
                        bytecode.push(0x01);
                        if arg == "null" {
                            bytecode.push(0x00);
                        } else if arg.starts_with('"') && arg.ends_with('"') {
                            bytecode.push(0x04);
                            let parsed = parse_string_literal(arg)?;
                            let bytes = parsed.as_bytes();
                            let len = bytes.len() as u32;
                            bytecode.extend_from_slice(&len.to_le_bytes());
                            bytecode.extend_from_slice(bytes);
                        } else if arg.starts_with('\'') && arg.ends_with('\'') {
                            bytecode.push(0x03);
                            let parsed = parse_char_literal(arg)?;
                            bytecode.extend_from_slice(&(parsed as u32).to_le_bytes());
                        } else if arg.contains('.') {
                            bytecode.push(0x02);
                            let val = arg.parse::<f64>()
                                .map_err(|e| format!("Failed to parse float '{}' on line {}: {}", arg, line_num, e))?;
                            bytecode.extend_from_slice(&val.to_le_bytes());
                        } else {
                            bytecode.push(0x01);
                            let val = parse_int(arg)
                                .map_err(|e| format!("Failed to parse integer '{}' on line {}: {}", arg, line_num, e))?;
                            bytecode.extend_from_slice(&val.to_le_bytes());
                        }
                    }
                    "load" => {
                        let val = args[0].parse::<u32>()
                            .map_err(|e| format!("Failed to parse index '{}' on line {}: {}", args[0], line_num, e))?;
                        bytecode.push(0x02);
                        bytecode.extend_from_slice(&val.to_le_bytes());
                    }
                    "store" => {
                        let val = args[0].parse::<u32>()
                            .map_err(|e| format!("Failed to parse index '{}' on line {}: {}", args[0], line_num, e))?;
                        bytecode.push(0x03);
                        bytecode.extend_from_slice(&val.to_le_bytes());
                    }
                    "jmp" => {
                        let label = &args[0];
                        let offset = labels.get(label)
                            .ok_or_else(|| format!("Undefined label '{}' on line {}", label, line_num))?;
                        bytecode.push(0x0E);
                        bytecode.extend_from_slice(&(*offset as u64).to_le_bytes());
                    }
                    "jz" => {
                        let label = &args[0];
                        let offset = labels.get(label)
                            .ok_or_else(|| format!("Undefined label '{}' on line {}", label, line_num))?;
                        bytecode.push(0x0D);
                        bytecode.extend_from_slice(&(*offset as u64).to_le_bytes());
                    }
                    "call" => {
                        if args.len() != 2 {
                            return Err(format!("'call' expects 2 arguments (label, num_args), got {} on line {}", args.len(), line_num));
                        }
                        let label = &args[0];
                        let num_args = args[1].parse::<u32>()
                            .map_err(|e| format!("Failed to parse num_args '{}' on line {}: {}", args[1], line_num, e))?;
                        let offset = labels.get(label)
                            .ok_or_else(|| format!("Undefined label '{}' on line {}", label, line_num))?;
                        bytecode.push(0x0B);
                        bytecode.extend_from_slice(&(*offset as u64).to_le_bytes());
                        bytecode.extend_from_slice(&num_args.to_le_bytes());
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    Ok(bytecode)
}

/// Assemble source code and extract function metadata
/// Returns (bytecode, function_map) where function_map is a HashMap of instruction_offset -> function_name
pub fn assemble_with_metadata(source: &str) -> Result<(Vec<u8>, HashMap<usize, String>), String> {
    let mut labels = HashMap::new();
    let mut current_offset = 0;
    let mut statements = Vec::new();
    let mut functions = HashMap::new();

    // Pass 1: Parse structure, compute offsets, and record labels (including functions)
    for (line_idx, line) in source.lines().enumerate() {
        let line_num = line_idx + 1;
        
        // Strip comments (find first occurrence of either ';' or '#')
        let cleaned = match (line.find(';'), line.find('#')) {
            (Some(i1), Some(i2)) => &line[..std::cmp::min(i1, i2)],
            (Some(i1), None) => &line[..i1],
            (None, Some(i2)) => &line[..i2],
            (None, None) => line,
        };

        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            continue;
        }

        if cleaned.ends_with(':') {
            let label_name = cleaned[..cleaned.len() - 1].trim().to_string();
            if label_name.is_empty() {
                return Err(format!("Empty label name on line {}", line_num));
            }
            if labels.contains_key(&label_name) {
                return Err(format!("Duplicate label '{}' on line {}", label_name, line_num));
            }
            labels.insert(label_name.clone(), current_offset);
            
            // Extract function names from labels like __fn_name
            if label_name.starts_with("__fn_") {
                if let Some(fn_name) = label_name.strip_prefix("__fn_") {
                    functions.insert(current_offset, fn_name.to_string());
                }
            }
        } else {
            let args = tokenize_line(cleaned, line_num)?;
            if args.is_empty() {
                continue;
            }
            let name = args[0].to_lowercase();
            let inst_args = args[1..].to_vec();

            let size = match name.as_str() {
                "nop" | "pop" | "add" | "sub" | "mul" | "div" | "eq" | "lt" | "ret" | "dup" |
                "newobj" | "getattr" | "setattr" | "and" | "or" | "xor" | "not" | "shl" | "shr" | "throw" | "catch_pop" => {
                    if !inst_args.is_empty() {
                        return Err(format!("'{}' expects no arguments, got {} on line {}", name, inst_args.len(), line_num));
                    }
                    1
                }
                "halt" => {
                    if inst_args.len() > 1 {
                        return Err(format!("'halt' expects at most 1 argument, got {} on line {}", inst_args.len(), line_num));
                    }
                    2
                }
                "const" => {
                    if inst_args.len() != 1 {
                        return Err(format!("'const' expects 1 argument, got {} on line {}", inst_args.len(), line_num));
                    }
                    get_const_size(&inst_args[0])?
                }
                "load" | "store" => {
                    if inst_args.len() != 1 {
                        return Err(format!("'{}' expects 1 argument, got {} on line {}", name, inst_args.len(), line_num));
                    }
                    5
                }
                "jz" | "jmp" | "try" => {
                    if inst_args.len() != 1 {
                        return Err(format!("'{}' expects 1 argument (label), got {} on line {}", name, inst_args.len(), line_num));
                    }
                    9
                }
                "call" => {
                    if inst_args.len() != 2 {
                        return Err(format!("'call' expects 2 arguments (label, num_args), got {} on line {}", inst_args.len(), line_num));
                    }
                    13
                }
                _ => return Err(format!("Unknown instruction '{}' on line {}", name, line_num)),
            };

            statements.push(Statement::Instruction {
                name,
                args: inst_args,
                line_num,
            });
            
            current_offset += size;
        }
    }

    // Pass 2: Generate bytecode using the label offsets
    let bytecode = assemble_internal(&statements, &labels)?;
    Ok((bytecode, functions))
}

/// Internal helper that uses already-computed labels
fn assemble_internal(statements: &[Statement], labels: &HashMap<String, usize>) -> Result<Vec<u8>, String> {
    let mut bytecode = Vec::new();

    for stmt in statements {
        match stmt {
            Statement::Instruction { name, args, line_num } => {
                match name.as_str() {
                    "nop" => bytecode.push(0x00),
                    "pop" => bytecode.push(0x04),
                    "add" => bytecode.push(0x05),
                    "sub" => bytecode.push(0x06),
                    "mul" => bytecode.push(0x07),
                    "div" => bytecode.push(0x08),
                    "eq" => bytecode.push(0x09),
                    "lt" => bytecode.push(0x0A),
                    "ret" => bytecode.push(0x0C),
                    "dup" => bytecode.push(0x10),
                    "newobj" => bytecode.push(0x11),
                    "getattr" => bytecode.push(0x12),
                    "setattr" => bytecode.push(0x13),
                    "and" => bytecode.push(0x14),
                    "or" => bytecode.push(0x15),
                    "xor" => bytecode.push(0x16),
                    "not" => bytecode.push(0x17),
                    "shl" => bytecode.push(0x18),
                    "shr" => bytecode.push(0x19),
                    "throw" => bytecode.push(0x1A),
                    "catch_pop" => bytecode.push(0x1C),
                    "const" => {
                        let arg = &args[0];
                        bytecode.push(0x01);
                        if arg == "null" {
                            bytecode.push(0x00);
                        } else if arg.starts_with('"') && arg.ends_with('"') {
                            bytecode.push(0x04);
                            let parsed = parse_string_literal(arg)?;
                            let bytes = parsed.as_bytes();
                            let len = bytes.len() as u32;
                            bytecode.extend_from_slice(&len.to_le_bytes());
                            bytecode.extend_from_slice(bytes);
                        } else if arg.starts_with('\'') && arg.ends_with('\'') {
                            bytecode.push(0x03);
                            let parsed = parse_char_literal(arg)?;
                            bytecode.extend_from_slice(&(parsed as u32).to_le_bytes());
                        } else if arg.contains('.') {
                            bytecode.push(0x02);
                            let val = arg.parse::<f64>()
                                .map_err(|e| format!("Failed to parse float '{}' on line {}: {}", arg, line_num, e))?;
                            bytecode.extend_from_slice(&val.to_le_bytes());
                        } else {
                            bytecode.push(0x01);
                            let val = parse_int(arg)
                                .map_err(|e| format!("Failed to parse integer '{}' on line {}: {}", arg, line_num, e))?;
                            bytecode.extend_from_slice(&val.to_le_bytes());
                        }
                    }
                    "load" | "store" => {
                        bytecode.push(if name == "load" { 0x02 } else { 0x03 });
                        let idx = args[0].parse::<u32>()
                            .map_err(|e| format!("Failed to parse index '{}' on line {}: {}", args[0], line_num, e))?;
                        bytecode.extend_from_slice(&idx.to_le_bytes());
                    }
                    "halt" => {
                        bytecode.push(0x0F);
                        if args.is_empty() {
                            bytecode.push(0);
                        } else {
                            let code = args[0].parse::<u8>()
                                .map_err(|e| format!("Failed to parse exit code '{}' on line {}: {}", args[0], line_num, e))?;
                            bytecode.push(code);
                        }
                    }
                    "jz" | "jmp" | "try" => {
                        bytecode.push(if name == "jz" { 0x0D } else if name == "jmp" { 0x0E } else { 0x1B });
                        let label = &args[0];
                        let offset = labels.get(label)
                            .ok_or_else(|| format!("Undefined label '{}' on line {}", label, line_num))?;
                        bytecode.extend_from_slice(&(*offset as u64).to_le_bytes());
                    }
                    "call" => {
                        if args.len() != 2 {
                            return Err(format!("'call' expects 2 arguments (label, num_args), got {} on line {}", args.len(), line_num));
                        }
                        let label = &args[0];
                        let num_args = args[1].parse::<u32>()
                            .map_err(|e| format!("Failed to parse num_args '{}' on line {}: {}", args[1], line_num, e))?;
                        let offset = labels.get(label)
                            .ok_or_else(|| format!("Undefined label '{}' on line {}", label, line_num))?;
                        bytecode.push(0x0B);
                        bytecode.extend_from_slice(&(*offset as u64).to_le_bytes());
                        bytecode.extend_from_slice(&num_args.to_le_bytes());
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    Ok(bytecode)
}

fn tokenize_line(s: &str, line_num: usize) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut chars = s.chars().peekable();

    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            // Parse string token
            let mut str_tok = String::new();
            str_tok.push(chars.next().unwrap()); // push opening quote
            let mut closed = false;
            while let Some(sc) = chars.next() {
                str_tok.push(sc);
                if sc == '\\' {
                    if let Some(esc) = chars.next() {
                        str_tok.push(esc);
                    }
                } else if sc == '"' {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err(format!("Unterminated string literal on line {}", line_num));
            }
            tokens.push(str_tok);
        } else if c == '\'' {
            // Parse char token
            let mut char_tok = String::new();
            char_tok.push(chars.next().unwrap()); // push opening quote
            let mut closed = false;
            while let Some(cc) = chars.next() {
                char_tok.push(cc);
                if cc == '\\' {
                    if let Some(esc) = chars.next() {
                        char_tok.push(esc);
                    }
                } else if cc == '\'' {
                    closed = true;
                    break;
                }
            }
            if !closed {
                return Err(format!("Unterminated char literal on line {}", line_num));
            }
            tokens.push(char_tok);
        } else {
            // Regular token
            let mut tok = String::new();
            while let Some(&rc) = chars.peek() {
                if rc.is_whitespace() {
                    break;
                }
                tok.push(chars.next().unwrap());
            }
            tokens.push(tok);
        }
    }

    Ok(tokens)
}

fn get_const_size(arg: &str) -> Result<usize, String> {
    if arg == "null" {
        Ok(1 + 1) // 1 opcode + 1 tag
    } else if arg.starts_with('"') && arg.ends_with('"') {
        let parsed = parse_string_literal(arg)?;
        Ok(1 + 1 + 4 + parsed.as_bytes().len())
    } else if arg.starts_with('\'') && arg.ends_with('\'') {
        Ok(1 + 1 + 4) // 1 opcode + 1 tag + 4 unicode scalar bytes
    } else if arg.contains('.') {
        Ok(1 + 1 + 8) // 1 opcode + 1 tag + 8 f64 bytes
    } else {
        Ok(1 + 1 + 8) // 1 opcode + 1 tag + 8 i64 bytes
    }
}

fn parse_string_literal(s: &str) -> Result<String, String> {
    if !s.starts_with('"') || !s.ends_with('"') || s.len() < 2 {
        return Err("String literal must be enclosed in double quotes".to_string());
    }
    let content = &s[1..s.len() - 1];
    let mut chars = content.chars().peekable();
    let mut result = String::new();

    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => result.push('\n'),
                Some('r') => result.push('\r'),
                Some('t') => result.push('\t'),
                Some('\\') => result.push('\\'),
                Some('\'') => result.push('\''),
                Some('"') => result.push('"'),
                Some(other) => return Err(format!("Unknown escape sequence \\{}", other)),
                None => return Err("Dangling escape sequence".to_string()),
            }
        } else {
            result.push(c);
        }
    }
    Ok(result)
}

fn parse_char_literal(s: &str) -> Result<char, String> {
    if !s.starts_with('\'') || !s.ends_with('\'') || s.len() < 3 {
        return Err("Char literal must be enclosed in single quotes".to_string());
    }
    let content = &s[1..s.len() - 1];
    let mut chars = content.chars();
    let first = chars.next().ok_or_else(|| "Empty char literal".to_string())?;

    if first == '\\' {
        let esc = chars.next().ok_or_else(|| "Dangling escape sequence in char".to_string())?;
        let res = match esc {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            '\\' => '\\',
            '\'' => '\'',
            '"' => '"',
            other => return Err(format!("Unknown escape sequence \\{}", other)),
        };
        if chars.next().is_some() {
            return Err("Char literal contains multiple characters".to_string());
        }
        Ok(res)
    } else {
        if chars.next().is_some() {
            return Err("Char literal contains multiple characters".to_string());
        }
        Ok(first)
    }
}

fn parse_int(s: &str) -> Result<i64, String> {
    if s.starts_with("0x") || s.starts_with("0X") {
        u64::from_str_radix(&s[2..], 16)
            .map(|val| val as i64)
            .map_err(|e| e.to_string())
    } else {
        s.parse::<i64>().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_assemble_simple() {
        let asm = "
            # Comment
            nop
            pop
            halt
        ";
        let bc = assemble(asm).unwrap();
        let expected = vec![0x00, 0x04, 0x0F, 0x00];
        assert_eq!(bc, expected);
    }

    #[test]
    fn test_assemble_constants() {
        let asm = "
            const null
            const 123
            const -456
            const 3.14
            const 'A'
            const '\\n'
            const \"hello \\\"world\\\"\"
        ";
        let bc = assemble(asm).unwrap();
        
        let mut expected = vec![
            0x01, 0x00, // CONST null
            0x01, 0x01, // CONST Integer 123
        ];
        expected.extend_from_slice(&123i64.to_le_bytes());
        
        expected.extend_from_slice(&[0x01, 0x01]); // CONST Integer -456
        expected.extend_from_slice(&((-456i64).to_le_bytes()));
        
        expected.extend_from_slice(&[0x01, 0x02]); // CONST Float 3.14
        expected.extend_from_slice(&(3.14f64.to_le_bytes()));

        expected.extend_from_slice(&[0x01, 0x03]); // CONST Char 'A'
        expected.extend_from_slice(&(('A' as u32).to_le_bytes()));

        expected.extend_from_slice(&[0x01, 0x03]); // CONST Char '\n'
        expected.extend_from_slice(&(('\n' as u32).to_le_bytes()));

        expected.extend_from_slice(&[0x01, 0x04]); // CONST String "hello \"world\""
        let s = "hello \"world\"";
        let s_len = s.len() as u32;
        expected.extend_from_slice(&s_len.to_le_bytes());
        expected.extend_from_slice(s.as_bytes());

        assert_eq!(bc, expected);
    }

    #[test]
    fn test_assemble_labels_and_jumps() {
        let asm = "
            start:
                const 10
                jz end
                jmp start
            end:
                halt
        ";
        let bc = assemble(asm).unwrap();
        
        // Let's compute expected offsets manually:
        // offset 0: CONST 10 (1 opcode + 1 tag + 8 value = 10 bytes)
        // offset 10: JZ end (1 opcode + 8 address = 9 bytes)
        // offset 19: JMP start (1 opcode + 8 address = 9 bytes)
        // offset 28: HALT (1 byte)
        // Total size = 29 bytes.
        // 'start' label = offset 0
        // 'end' label = offset 28
        
        let mut expected = vec![];
        // const 10
        expected.extend_from_slice(&[0x01, 0x01]);
        expected.extend_from_slice(&10i64.to_le_bytes());
        // jz end (target offset = 28)
        expected.push(0x0D);
        expected.extend_from_slice(&28u64.to_le_bytes());
        // jmp start (target offset = 0)
        expected.push(0x0E);
        expected.extend_from_slice(&0u64.to_le_bytes());
        // halt
        expected.push(0x0F);
        expected.push(0x00);

        assert_eq!(bc, expected);
    }

    #[test]
    fn test_assemble_subroutine_calls() {
        let asm = "
            jmp main
            func:
                add
                ret
            main:
                const 5
                const 6
                call func 2
                halt
        ";
        let bc = assemble(asm).unwrap();
        
        // Offset mapping:
        // 0: JMP main (9 bytes) -> target = 11
        // 9: func label
        // 9: ADD (1 byte)
        // 10: RET (1 byte)
        // 11: main label
        // 11: CONST 5 (10 bytes)
        // 21: CONST 6 (10 bytes)
        // 31: CALL func 2 (1 opcode + 8 addr + 4 args = 13 bytes) -> target = 9, args = 2
        // 44: HALT (1 byte)
        
        let mut expected = vec![];
        // jmp main (offset 11)
        expected.push(0x0E);
        expected.extend_from_slice(&11u64.to_le_bytes());
        // add
        expected.push(0x05);
        // ret
        expected.push(0x0C);
        // const 5
        expected.extend_from_slice(&[0x01, 0x01]);
        expected.extend_from_slice(&5i64.to_le_bytes());
        // const 6
        expected.extend_from_slice(&[0x01, 0x01]);
        expected.extend_from_slice(&6i64.to_le_bytes());
        // call func 2 (addr = 9, args = 2)
        expected.push(0x0B);
        expected.extend_from_slice(&9u64.to_le_bytes());
        expected.extend_from_slice(&2u32.to_le_bytes());
        // halt
        expected.push(0x0F);
        expected.push(0x00);

        assert_eq!(bc, expected);
    }

    #[test]
    fn test_assembler_errors() {
        assert!(assemble("const").is_err());
        assert!(assemble("load").is_err());
        assert!(assemble("load abc").is_err());
        assert!(assemble("jz undefined_label").is_err());
        assert!(assemble("duplicate:\nduplicate:\nhalt").is_err());
        assert!(assemble("call func").is_err());
        assert!(assemble("const \"unterminated").is_err());
        assert!(assemble("halt 256").is_err());
        assert!(assemble("halt -1").is_err());
    }

    #[test]
    fn test_string_special_characters() {
        // Test assembly of string with all escape sequences: \n, \r, \t, \\, \', \"
        let asm = "
            const \"line1\\nline2\\r\\twith\\\\slash\\\'single\\\"double\"
        ";
        let bc = assemble(asm).unwrap();
        
        let mut expected = vec![0x01, 0x04]; // CONST String
        let s = "line1\nline2\r\twith\\slash'single\"double";
        let s_len = s.len() as u32;
        expected.extend_from_slice(&s_len.to_le_bytes());
        expected.extend_from_slice(s.as_bytes());
        
        assert_eq!(bc, expected);
        
        // Test invalid escape sequences
        assert!(assemble("const \"invalid\\escape\"").is_err());
        assert!(assemble("const \"dangling\\ \"").is_err());
    }
}
