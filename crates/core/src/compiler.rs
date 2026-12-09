
use std::path::{Path, PathBuf};

use crate::lexer::{Lexer};
use crate::parser::Parser ;
use crate::codegen::{CodeGen};
use crate::module::{ModuleBuilder, Module};


// // ===== Public API =====

/// Parse and compile source to a `Module` using the direct bytecode.
pub fn compile_to_module(name: &str, source: &str) -> Result<Module, String> {
    let mut lexer = Lexer::new(source);
    let tokens = lexer.tokenize()?;
    let mut parser = Parser::new(tokens);
    let program = parser.parse()?;
    let mut mb = ModuleBuilder::new(name);
    {
        let mut codegen = CodeGen::new(&mut mb);
        codegen.generate(&program)?;
    }
    Ok(mb.build())
}

pub fn compile(name: &str, source: &str) -> Result<Vec<u8>, String> {
    let module = compile_to_module(name, source)?;
    let bytes = module.to_bytes();
    Ok(bytes)
}

pub fn compile_file(path: &str, out: Option<&str>) -> Result<String, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read file '{}': {}", path, e))?;
    let bytes = compile(path, &source)?;
    let p = Path::new(path);
    let ybc_file: PathBuf = if let Some(o) = out {
        o.into()
    } else {

        let parent = p
        .parent()
        .ok_or_else(|| format!("Unable to get parent directory: {}", path))?;
        let d = parent.join("__ybc__");
        std::fs::create_dir_all(&d)
            .map_err(|e| format!("Unable to create directory '{}': {}", d.display(), e))?;
        let stem = p
            .file_stem()
            .ok_or_else(|| format!("Unable to get file name: {}", path))?;
        d.join(stem).with_extension("ybc")
    };

    std::fs::write(&ybc_file, bytes)
        .map_err(|e| {
            format!(
                "Failed to write compiled bytecode to '{}': {}",
                ybc_file.display(),
                e
            )
        })?;

    Ok(ybc_file.to_string_lossy().into_owned())
}

// ===== Tests =====

#[cfg(test)]
mod tests {
    use crate::{error::{YsError, YsErrorKind}, opcodes::OpCode, vm::{YsVM, YsVMConfig}};
    use std::io::Read;

use super::*;

    /// Test-only [`crate::module::ModuleLoader`] that serves already-compiled
    /// in-memory modules.
    ///
    /// `import { x } from "name"` resolves through the VM's module loaders; this
    /// one maps the registered names to their bytecode so import tests don't
    /// need to touch the filesystem.
    #[derive(Debug)]
    struct TestModuleLoader {
        modules: Vec<(String, Vec<u8>)>,
    }

    impl TestModuleLoader {
        fn new(modules: &[(&str, crate::module::Module)]) -> Self {
            Self {
                modules: modules
                    .iter()
                    .map(|(name, m)| ((*name).to_string(), m.to_bytes()))
                    .collect(),
            }
        }
    }

    impl crate::mloader::ModuleLoader for TestModuleLoader {
        fn name(&self) -> &'static str {
            "test-memory"
        }

        fn load_module(
            &self,
            bc: &mut dyn Read,
        ) -> Result<crate::module::Module, YsError> {
            let mut buf = Vec::new();
            bc.read_to_end(&mut buf)
                .map_err(|e| YsError::with_message(e.to_string()))?;
            crate::module::Module::from_bytes(&buf).map_err(|e| {
                YsError::with_kind_message(
                    YsErrorKind::RuntimeError,
                    format!("Invalid module bytecode: {}", e),
                )
            })
        }

        fn resolve(&self, path: &str) -> Result<Box<dyn Read>, YsError> {
            match self.modules.iter().find(|(name, _)| name == path) {
                Some((_, bytes)) => Ok(Box::new(std::io::Cursor::new(bytes.clone()))),
                None => Err(YsError::with_kind_message(
                    YsErrorKind::RuntimeError,
                    format!("TestModuleLoader: unknown module '{}'", path),
                )),
            }
        }
    }

    /// Run a YS source program in a fresh VM and return its exit value.
    ///
    /// Compile errors are returned as `Err` by `compile_to_bytes`; runtime errors
    /// (uncaught `throw`, failing module loads, ...) are propagated by the VM.
    fn run_script(source: &str) -> Result<i64, String> {
        run_script_loaded(source, &[])
    }

    /// Like [`run_script`], additionally exposing the given in-memory modules to
    /// `import` / `import ... as` statements.
    fn run_script_loaded(
        source: &str,
        modules: &[(&str, crate::module::Module)],
    ) -> Result<i64, String> {
        let bytecode = compile("main", source)?;

        let mut vm = YsVM::new(YsVMConfig::new(false, true));
        if !modules.is_empty() {
            let loader: &'static TestModuleLoader =
                Box::leak(Box::new(TestModuleLoader::new(modules)));
            std::sync::Arc::get_mut(&mut vm)
                .expect("fresh VM should be uniquely owned")
                .register_mloader(loader);
        }

        vm.try_run_bc(&bytecode)
            .map(|code| code as i64)
            .map_err(|e| format!("{}: {}", e.kind, e.message.unwrap_or_default()))
    }

    #[test]
    fn test_basic_return() {
        assert_eq!(run_script("return 42;").unwrap(), 42);
        assert_eq!(run_script("return 0;").unwrap(), 0);
        assert_eq!(run_script("return;").unwrap(), 0);
    }

    #[test]
    fn test_small_constants_use_compact_opcodes() {
        // Small ints 0..=9 and booleans use dedicated 1-byte opcodes; larger
        // values (and negatives) still fall back to the 5-byte `CONST <idx>`.
        let code = "
            let a = 0;
            let b = 9;
            let t = true;
            let f = false;
            let c = 10;
            return 0;
        ";
        let module = compile_to_module("main", code).unwrap();
        let instrs = &module.functions[0].instructions;

        // Each `let x = <lit>;` is: <push-lit> `store <slot>` (store = 5 bytes),
        // so the literals land at offsets 0, 6, 12, 18, 24.
        assert_eq!(instrs[0], OpCode::CONST_0 as u8);
        assert_eq!(instrs[1], OpCode::STORE as u8);
        assert_eq!(instrs[6], OpCode::CONST_9 as u8);
        assert_eq!(instrs[12], OpCode::CONST_TRUE as u8);
        assert_eq!(instrs[18], OpCode::CONST_FALSE as u8);
        assert_eq!(instrs[24], OpCode::CONST as u8); // 10 is outside 0..=9

        // The inline forms must not intern constant-pool entries.
        use crate::module::Constant;
        let pool = &module.constants.constants;
        assert!(!pool.iter().any(|c| matches!(c, Constant::Integer(0) | Constant::Integer(9))));
        assert!(!pool.iter().any(|c| matches!(c, Constant::Bool(_))));
        assert!(pool.iter().any(|c| matches!(c, Constant::Integer(10))));
    }

    #[test]
    fn test_each_small_int_literal_uses_dedicated_opcode() {
        for n in 0..=9u8 {
            let code = format!("let x = {};\nreturn 0;", n);
            let module = compile_to_module("main", &code).unwrap();
            let instrs = &module.functions[0].instructions;

            let expected = OpCode::try_from(OpCode::CONST_0 as u8 + n).unwrap();
            assert_eq!(instrs[0], expected as u8, "literal {} should use {:?}", n, expected);
            assert_eq!(instrs[1], OpCode::STORE as u8, "literal {} should be pushed then stored", n);

            assert!(
                !module.constants.constants.iter().any(
                    |c| matches!(c, crate::module::Constant::Integer(v) if *v == n as i64)
                ),
                "literal {} should not be interned in the constant pool",
                n
            );
        }
    }

    #[test]
    fn test_bool_literals_use_compact_opcodes() {
        let module = compile_to_module("main", "let t = true;\nlet f = false;\nreturn 0;").unwrap();
        let instrs = &module.functions[0].instructions;
        assert_eq!(instrs[0], OpCode::CONST_TRUE as u8);
        assert_eq!(instrs[1], OpCode::STORE as u8);
        assert_eq!(instrs[6], OpCode::CONST_FALSE as u8);
        assert_eq!(instrs[7], OpCode::STORE as u8);
        assert!(
            !module.constants.constants.iter().any(|c| matches!(c, crate::module::Constant::Bool(_))),
            "booleans should not be interned in the constant pool"
        );
    }

    #[test]
    fn test_large_int_literals_fall_back_to_pool_const() {
        // Values outside 0..=9 (and negatives) keep using the 5-byte CONST form.
        for n in [10i64, 42, 1000, -1, -9] {
            let code = format!("let x = {};\nreturn 0;", n);
            let module = compile_to_module("main", &code).unwrap();
            let instrs = &module.functions[0].instructions;

            assert_eq!(instrs[0], OpCode::CONST as u8, "literal {} should use CONST", n);
            assert!(
                module.constants.constants.iter().any(
                    |c| matches!(c, crate::module::Constant::Integer(v) if *v == n)
                ),
                "literal {} should be interned in the constant pool",
                n
            );
        }
    }

    #[test]
    fn test_compact_constants_execute_correctly() {
        let code = "
            let a = 0;
            let b = 9;
            let t = true;
            let f = false;
            let c = 10;
            if t { a = a + 1; }
            if f { a = a + 100; }
            if b == 9 { if c == 10 { return a; } }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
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
    fn test_match_literal_arms() {
        let code = "
            fn classify(n) {
                match n {
                    0 => return 10;
                    1 => return 20;
                    _ => return 30;
                }
            }
            if classify(0) != 10 { return 1; }
            if classify(1) != 20 { return 2; }
            if classify(7) != 30 { return 3; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_or_patterns() {
        // Regression: a successful non-final pattern must jump straight to the
        // arm body instead of falling through into the next pattern's test.
        let code = "
            fn bucket(n) {
                match n {
                    1 | 2 | 3 => return 1;
                    4 | 5 => return 2;
                    _ => return 3;
                }
            }
            let r = 0;
            for n in 1..=5 {
                r = r * 10 + bucket(n);
            }
            // bucket(1..=5) = 1 1 1 2 2 -> 11122
            if r != 11122 { return 1; }
            if bucket(0) != 3 { return 2; }
            if bucket(9) != 3 { return 3; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_range_patterns() {
        let code = "
            fn band(n) {
                match n {
                    0..10 => return 1;
                    10..=19 => return 2;
                    _ => return 3;
                }
            }
            if band(0) != 1 { return 1; }
            if band(9) != 1 { return 2; }
            if band(10) != 2 { return 3; }
            if band(19) != 2 { return 4; }
            if band(20) != 3 { return 5; }
            if band(-1) != 3 { return 6; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_wildcard_and_binding() {
        let code = "
            fn double(n) {
                match n {
                    _ => return n * 2;
                }
            }
            fn inc(n) {
                match n {
                    v => return v + 1;
                }
            }
            if double(4) != 8 { return 1; }
            if inc(4) != 5 { return 2; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_guard() {
        // The guard reads a module-level binding captured as an upvalue.
        let code = "
            let limit = 10;
            fn grade(n) {
                match n {
                    v if v > limit => return 2;
                    0 => return 0;
                    _ => return 1;
                }
            }
            if grade(11) != 2 { return 1; }
            if grade(0) != 0 { return 2; }
            if grade(5) != 1 { return 3; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_in_lambda_captures_outer() {
        let code = "
            let limit = 5;
            let f = |n| {
                match n {
                    v if v > limit => return 1;
                    _ => return 0;
                }
            };
            if f(9) != 1 { return 1; }
            if f(1) != 0 { return 2; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_subject_evaluated_once() {
        let code = "
            let calls = 0;
            fn subject() {
                calls += 1;
                return 3;
            }
            match subject() {
                1 => { }
                3 => { }
                _ => { }
            }
            if calls != 1 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_no_arm_matches_falls_through() {
        let code = "
            let hit = 0;
            match 42 {
                1 => { hit = 1; }
                2 => { hit = 2; }
            }
            if hit != 0 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_binding_does_not_leak_or_shadow_outer() {
        let code = "
            let x = 100;
            let got = 0;
            match 7 {
                x => { got = x; }
            }
            if got != 7 { return 1; }
            if x != 100 { return 2; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_literals_of_every_type() {
        // Literal patterns are compared with `==`, which does not coerce
        // between int and float: the `1.5` pattern never matches the int `2`.
        let code = "
            fn kind(v) {
                match v {
                    true => return 1;
                    false => return 2;
                    null => return 3;
                    'a' => return 4;
                    \"s\" => return 5;
                    1.5 => return 6;
                    7 => return 7;
                    _ => return 8;
                }
            }
            if kind(true) != 1 { return 1; }
            if kind(false) != 2 { return 2; }
            if kind(null) != 3 { return 3; }
            if kind('a') != 4 { return 4; }
            if kind(\"s\") != 5 { return 5; }
            if kind(1.5) != 6 { return 6; }
            if kind(7) != 7 { return 7; }
            if kind(\"z\") != 8 { return 8; }
            if kind(2.0) != 8 { return 9; }
            if kind(2) != 8 { return 10; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_patterns_use_eq_semantics() {
        let code = "
            fn f(v) {
                match v {
                    true => return 1;
                    _ => return 0;
                }
            }
            if f(1) != 0 { return 1; }
            if f(true) != 1 { return 2; }
            if f(0) != 0 { return 3; }
            if f(2) != 0 { return 4; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_range_patterns_compare_across_int_and_float() {
        // Range patterns use `<`, which (unlike `==`) does coerce int <-> float.
        let code = "
            fn band(n) {
                match n {
                    0.5..2.5 => return 1;
                    _ => return 2;
                }
            }
            if band(1) != 1 { return 1; }
            if band(2.0) != 1 { return 2; }
            if band(3) != 2 { return 3; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_nested() {
        let code = "
            fn grid(a, b) {
                match a {
                    0 => match b {
                        0 => return 1;
                        _ => return 2;
                    }
                    _ => return 3;
                }
            }
            if grid(0, 0) != 1 { return 1; }
            if grid(0, 5) != 2 { return 2; }
            if grid(5, 0) != 3 { return 3; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_break_inside_loop() {
        let code = "
            let found = -1;
            for i in 0..10 {
                match i {
                    4 => { found = i; break; }
                    _ => { }
                }
            }
            if found != 4 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 0);
    }

    #[test]
    fn test_match_parse_errors() {
        // A non-identifier pattern expression (here a field access) is a literal
        // pattern, and the arm body may be a single statement.
        let ok = "
            let obj = {code: 3};
            let r = 0;
            match obj.code {
                3 => r = 1;
                _ => r = 2
            }
            return r;
        ";
        assert_eq!(run_script(ok).unwrap(), 1);

        // Missing `=>` is reported at parse time.
        assert!(run_script("match 1 { 1 : 1 } return 0;").is_err());
        // Unterminated `match` block.
        assert!(run_script("match 1 { 1 => 1 ").is_err());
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
    fn test_deep_nested_closures() {
        let code = "
            fn f() {
                let x = 3
                fn f2() {
                    let y = 4
                    fn f3() {
                        let z = 5
                        fn f4() {
                            return x+y+z
                        }

                        return || f4() + (||x*y)()
                    }

                    return f3
                }
                return f2
            }
            return f()()()()
        ";
         assert_eq!(run_script(code).unwrap(), 24);
    }

    #[test]
    fn test_iterators() {
        let code = "
            let a = 2
            let arr=[1,2,3]
            return arr.iter().map(|i, p|[i*a, p]).filter(|i|i%4!=0).collect(||0, |c, i| c+i)
        ";
         assert_eq!(run_script(code).unwrap(), 8);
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
    fn test_break_in_try_runs_finally() {
        let code = r#"
            let sum = 0;
            for i in 0..10 {
                try {
                    if i == 3 { break; }
                    sum = sum + i;
                } catch (e) {
                    sum = sum + 50;
                } finally {
                    sum = sum + 10;
                }
            }
            return sum;
        "#;
        // i = 0,1,2 add 0+1+2 plus 30 from `finally`, then the `break` at i = 3
        // still runs `finally`: 33 + 10 = 43.
        assert_eq!(run_script(code).unwrap(), 43);
    }

    #[test]
    fn test_break_in_catch_runs_finally() {
        let code = r#"
            let sum = 0;
            let idx = 0;
            for {
                try {
                    if idx == 2 { throw "stop"; }
                    sum = sum + 1;
                } catch (e) {
                    break;
                } finally {
                    sum = sum + 10;
                }
                idx = idx + 1;
            }
            return sum;
        "#;
        // idx = 0,1 add 2 and run `finally` twice (20); idx = 2 throws, the
        // `catch` breaks, and `finally` still runs once more: 22 + 10 = 32.
        assert_eq!(run_script(code).unwrap(), 32);
    }

    #[test]
    fn test_continue_in_try_runs_finally() {
        let code = r#"
            let sum = 0;
            for i in 0..5 {
                try {
                    if i % 2 == 0 { continue; }
                    sum = sum + i;
                } finally {
                    sum = sum + 10;
                }
            }
            return sum;
        "#;
        // Every iteration adds 10 (50); odd iterations also add 1 + 3 = 4.
        assert_eq!(run_script(code).unwrap(), 54);
    }

    #[test]
    fn test_return_in_try_runs_finally() {
        let code = r#"
            let flag = 0;
            fn f() {
                try {
                    return 7;
                } finally {
                    flag = flag + 1;
                }
            }
            let r = f();
            return r * 10 + flag;
        "#;
        assert_eq!(run_script(code).unwrap(), 71);
    }

    #[test]
    fn test_break_runs_nested_finally_innermost_first() {
        let code = r#"
            let log = 0;
            for i in 0..3 {
                try {
                    try {
                        if i == 1 { break; }
                        log = log + 1;
                    } finally {
                        log = log + 10;
                    }
                } finally {
                    log = log + 100;
                }
            }
            return log;
        "#;
        // i = 0: 1 + 10 + 100 = 111. i = 1: break -> 10 then 100 -> 221.
        assert_eq!(run_script(code).unwrap(), 221);
    }

    #[test]
    fn test_break_out_of_inner_loop_does_not_run_outer_finally() {
        let code = r#"
            let n = 0;
            try {
                for i in 0..5 { if i == 2 { break; } n = n + 1; }
            } finally {
                n = n + 100;
            }
            return n;
        "#;
        // The `break` only leaves the loop, which is inside the `try`.
        assert_eq!(run_script(code).unwrap(), 102);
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
    fn test_normal_try_catch_finally() {
        let code = r#"
            try {
                let a = 3, b = 4
                print(a+b)
            } catch (e) {
                print("unreachable")
            } finally {
                print("finally, ok")
            }
        "#;
        assert!(run_script(code).is_ok());
    }


    #[test]
    fn test_try_without_catch_or_finally_error() {
        let source = "
            try {
                let x = 1;
            }
        ";
        // This should fail at parse time (try needs catch or finally)
        let module = compile_to_module("main", source);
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
        let module = compile_to_module("main", source).unwrap();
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
        let module = compile_to_module("main", source).unwrap();
        let has_exported = module.functions.iter().any(|f| f.is_exported());
        assert!(!has_exported, "fn decl should not set FUNC_EXPORTED flag");
    }

    // ---- Import/export compiler tests ----

    /// Helper: compile main source with `import`, expose one in-memory library
    /// module under `lib_name`, run it, and return the exit code.
    fn run_import_script(
        main_source: &str,
        lib_name: &str,
        lib_module: crate::module::Module,
    ) -> Result<i64, String> {
        run_script_loaded(main_source, &[(lib_name, lib_module)])
    }

    /// Helper: build a tiny library module with exported functions, each
    /// returning a constant. Each entry is `(name, return_value)`.
    fn make_lib(exports: &[(&str, i64)]) -> crate::module::Module {
        let mut source = String::new();
        for (name, value) in exports {
            source.push_str(&format!("export fn {}() {{ return {} }}\n", name, value));
        }
        compile_to_module("lib", &source).expect("library should compile")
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
    fn test_import_non_exported_returns_err() {
        let main_src = r#"
            import { secret } from "lib";
            if secret == null { return 1; }
            return 0;
        "#;
        // lib has no exported function named "secret"
        let lib = make_lib(&[("greet", 42)]);
        assert!(run_import_script(main_src, "lib", lib).is_err());
    }

    #[test]
    fn test_import_function_with_argument() {
        let lib = compile_to_module("lib", "export fn double(x) { return x * 2 }\n").unwrap();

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
        // main imports from two independently compiled modules.
        let lib_a = compile_to_module("lib_a", "export fn get_a() { return 100 }\n").unwrap();
        let lib_b = compile_to_module("lib_b", "export fn get_b() { return 200 }\n").unwrap();

        let main_src = r#"
            import { get_a } from "lib_a";
            import { get_b } from "lib_b";
            let x = get_a() + get_b();
            if x == 300 { return 1; }
            return 0;
        "#;
        assert_eq!(
            run_script_loaded(main_src, &[("lib_a", lib_a), ("lib_b", lib_b)]).unwrap(),
            1
        );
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
        assert!(run_import_script(main_src, "lib", lib).is_err());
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
        let module = compile_to_module("main", source).unwrap();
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
    fn test_import_module_as_non_exported_return_err() {
        let lib = make_lib(&[("greet", 42)]);
        let main_src = r#"
            import "lib" as m
            if m.nonexistent == null { return 1; }
            return 0;
        "#;
        assert!(run_import_script(main_src, "lib", lib).is_err());
    }

    #[test]
    fn test_import_module_as_multiple_modules() {
        let lib_a = compile_to_module("lib_a", "export fn get_a() { return 10 }\n").unwrap();
        let lib_b = compile_to_module("lib_b", "export fn get_b() { return 20 }\n").unwrap();

        let main_src = r#"
            import "lib_a" as a
            import "lib_b" as b
            let sum = a.get_a() + b.get_b()
            if sum == 30 { return 1; }
            return 0;
        "#;
        assert_eq!(
            run_script_loaded(main_src, &[("lib_a", lib_a), ("lib_b", lib_b)]).unwrap(),
            1
        );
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
                let lam = |x| x;
                return c() + lam(0);
            }
            let top_lambda = |x| x;
            return 0;
        ";
        let module = compile_to_module("main", source).unwrap();

        // Module-level code function is __init__@0 and sits at index 0.
        assert!(module.functions.iter().find(|f| {f.name == "__init__@0"}).is_some());

        // Module-level functions are NOT prefixed with __init__@0.
        assert!(module.functions.iter().any(|f| f.name == "a"),
            "module fn 'a' should be unprefixed");
        assert!(module.functions.iter().any(|f| f.name == "b"),
            "module fn 'b' should be unprefixed");

        // Nested functions are joined with '$' from the module-level function.
        assert!(module.functions.iter().any(|f| f.name == "b$c"),
            "nested fn inside 'b' should be named 'b$c'");
        assert!(module.functions.iter().any(|f| f.name.starts_with("b$__lambda_@")),
            "lambda inside 'b' should be prefixed 'b$__lambda_N'");
        assert!(module.functions.iter().any(|f| f.name.starts_with("__lambda_@")),
            "module-level lambda should be prefixed with '__lambda_@'");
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

    // ---- First-class ranges & iterator protocol ----

    #[test]
    fn test_range_rev_descending() {
        // `(0..5).rev()` iterates 4, 3, 2, 1, 0.
        let code = "
            let s = 0;
            for i in (0..5).rev() {
                s = s * 10 + i;
            }
            if s == 43210 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_range_inclusive() {
        let code = "
            let sum = 0;
            for i in 0..=5 {
                sum = sum + i;
            }
            if sum == 15 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_range_is_first_class_and_reusable() {
        // A range can be stored, passed around, and iterated multiple times.
        let code = "
            fn sum(r) {
                let t = 0;
                for x in r { t = t + x; }
                return t;
            }
            let r = 1..5;
            if sum(r) == 10 { if sum(r) == 10 { return 1; } }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_for_each_string_chars() {
        // Strings iterate as integer character codes.
        let code = "
            let n = 0;
            let total = 0;
            for ch in \"abc\" {
                n = n + 1;
                total = total + ch.asInt();
            }
            if n == 3 { if total == 97 + 98 + 99 { return 1; } }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_array_rev() {
        let code = "
            let a = [1, 2, 3];
            let s = 0;
            for e in a.rev() {
                s = s * 10 + e;
            }
            if s == 321 { return 1; }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_listcomp_range_rev_inclusive() {
        // Array equality compares identity, so encode each list as an integer.
        let code = "
            fn toint(a) {
                let v = 0;
                for x in a { v = v * 10 + x; }
                return v;
            }
            let fwd = [x for x in 0..5];
            if toint(fwd) == 1234 {
                let rev = [x for x in (0..5).rev()];
                if toint(rev) == 43210 {
                    let inc = [x for x in 0..=3];
                    if toint(inc) == 123 { return 1; }
                }
            }
            return 0;
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    // ---- Y routines (yr / await) ----

    #[test]
    fn test_yr_await_returns_value() {
        let code = "
            fn compute() { return 42 }
            let r = yr compute()
            let v = await r
            if v == 42 { return 1 }
            return 0
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_await_direct_yr_call() {
        let code = "
            fn double(x) { return x + x }
            let v = await yr double(21)
            if v == 42 { return 1 }
            return v
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_yr_passes_arguments() {
        let code = "
            fn add(a, b) { return a + b }
            let x = 40
            let v = await yr add(x, 2)
            if v == 42 { return 1 }
            return 0
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_multiple_yr_awaited() {
        let code = "
            fn a() { return 10 }
            fn b() { return 20 }
            fn c() { return 30 }
            let ra = yr a()
            let rb = yr b()
            let rc = yr c()
            let sum = await ra + await rb + await rc
            if sum == 60 { return 1 }
            return 0
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_yr_routine_can_not_be_awaited_twice() {
        // Once a Y routine has finished, awaiting it again yields the value.
        let code = "
            fn value() { return 7 }
            let r = yr value()
            let a = await r
            let b = await r
            if a == 7 { if b == 7 { return 1 } }
            return 0
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_yr_spawned_without_await_does_not_block() {
        // A fired-and-forgotten Y routine still lets the module return.
        let code = "
            fn side() { return 1 }
            let r = yr side()
            return 5
        ";
        assert_eq!(run_script(code).unwrap(), 5);
    }

    #[test]
    fn test_await_inside_yr_routine() {
        let code = "
            fn add(a, b) { return a + b }
            fn compute() {
                let v = await yr add(2, 3)
                return v * 2
            }
            let r = await yr compute()
            if r == 10 { return 1 }
            return 0
        ";
        assert_eq!(run_script(code).unwrap(), 1);
    }

    #[test]
    fn test_await_non_routine_is_error() {
        // `await` on a value that is not a Y routine fails at runtime.
        assert!(run_script("let x = await 5\n").is_err());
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

    #[test]
    fn test_codegen_emits_named_locals_and_params() {
        let m = compile_to_module(
            "dbg.ys",
            "fn add(a, b) { let s = a + b; return s }\nlet x = 1\nlet z = add(x, 2)",
        )
        .unwrap();

        let (_, add) = m.load_function("add").unwrap();
        assert_eq!(add.num_args, 2);
        let names: Vec<_> = add.debug_info.locals.iter().map(|l| l.name.as_str()).collect();
        assert!(names.contains(&"a"));
        assert!(names.contains(&"b"));
        assert!(names.contains(&"s"));
        // Named ranges are non-empty.
        for l in &add.debug_info.locals {
            assert!(l.end_ip > l.start_ip, "empty range for {}", l.name);
        }

        let (_, init) = m.load_function("__init__@0").unwrap();
        let x = init
            .debug_info
            .locals
            .iter()
            .find(|l| l.name == "x")
            .expect("module-level x should be recorded");
        assert!(x.end_ip > x.start_ip);
    }

    #[test]
    fn test_codegen_records_upvalue_names() {
        let m = compile_to_module(
            "dbg.ys",
            "let outer = 1\nfn f() { return outer }\nlet y = f()",
        )
        .unwrap();
        let (_, f) = m.load_function("f").unwrap();
        assert_eq!(f.debug_info.upvalues, vec!["outer".to_string()]);
    }
}
