use std::collections::HashMap;

use crate::codegen::BlockScopeType::Else;
use crate::parser::{BinOp, Expr, MatchArm, MatchPattern, Stmt, UnOp};

#[derive(Debug, Clone, Copy)]
enum VarRef {
    Local(usize),
    Upvalue(usize),
}

#[derive(Debug, Clone)]
struct VarInfo {
    slot: usize,
    is_const: bool,
}

#[derive(Debug, Clone)]
pub enum BlockScopeType {
    Fn,
    Block,
    If,
    ElseIf,
    Else,
    Loop {
        cont_label: String,
        blk_label: String,
    },
    Try {
        fin_label: Option<String>,
    },
    Catch {
        fin_label: Option<String>,
    },
    Finally,
    Match,
    MatchArm,
}

#[derive(Debug, Clone)]
pub struct BlockScope {
    vars: HashMap<String, VarInfo>,
    typ: BlockScopeType,
    start_slot: usize,
}

impl BlockScope {
    fn new(vars: HashMap<String, VarInfo>, typ: BlockScopeType, start_slot: usize) -> Self {
        Self {
            vars,
            typ,
            start_slot,
        }
    }

    fn emit_exit(&self, cg: &mut CodeGen) {
        cg.bc.exit_block(self.start_slot as u32);
    }

    fn get(&self, name: &str) -> Option<&VarInfo> {
        self.vars.get(name)
    }
}

/// function scope
#[derive(Debug, Clone, Default)]
pub struct Scope {
    scopes: Vec<BlockScope>,
    /// Variables captured from enclosing scopes, in order (upvalue slot index = position).
    captures: Vec<String>,
    module_scope: bool,
}

impl Scope {
    fn new(name: &str, params: &[String], body: &[Stmt], cg: &mut CodeGen) -> Result<Self, String> {
        let mut map = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            map.insert(
                p.clone(),
                VarInfo {
                    slot: i,
                    is_const: false,
                },
            );
        }
        let blk = BlockScope::new(map, BlockScopeType::Fn, 0);
        let mut scope = Scope {
            scopes: vec![blk],
            captures: Vec::new(),
            module_scope: false,
        };
        let module_scope = name == MODULE_INIT;
        if module_scope {
            // pre-declare top level declarations
            // scope.module_scope = false
            for s in body {
                match s {
                    Stmt::Let { name, .. } => {
                        scope.declare(name, false, cg)?;
                    }
                    Stmt::Const { name, .. }
                    | Stmt::FnDecl { name, .. }
                    | Stmt::Export { name, .. } => {
                        scope.declare(name, true, cg)?;
                    }
                    
                    _ => {}
                }
            }
            scope.module_scope = true;
        }

        Ok(scope)
    }

    fn push(&mut self, typ: BlockScopeType) {
        self.scopes
            .push(BlockScope::new(HashMap::new(), typ, self.next_slot()));
    }

    fn next_slot(&self) -> usize {
        let slot = if self.scopes.is_empty() {
            0
        } else {
            let blk = self.scopes.last().unwrap();
            blk.start_slot + blk.vars.len()
        };
        slot
    }

    fn pop(&mut self, cg: &mut CodeGen) {
        let s = self.scopes.pop().unwrap();
        let end = cg.bc.len() as u32;
        for v in s.vars.values() {
            cg.close_local(v.slot, end);
        }
        if s.vars.is_empty() {
            return; // nothing to cleanup
        }
        s.emit_exit(cg);
    }

    fn declare(&mut self, name: &str, is_const: bool, cg: &mut CodeGen) -> Result<usize, String> {
        if name == "_" {
            // _ means not caring about it
            return self.declare_temp(cg);
        }
        if self.module_scope && self.scopes.len() == 1 { // module top level declarations were declared before
            let v = self.scopes.last().unwrap().vars.get(name);
            if let Some(v) = v {
                return Ok(v.slot);
            }
        }
        if self.scopes.last().unwrap().vars.contains_key(name) {
            return Err(format!(
                "Variable '{}' already declared in this scope",
                name
            ));
        }
        let slot = self.next_slot();
        self.scopes
            .last_mut()
            .unwrap()
            .vars
            .insert(name.to_string(), VarInfo { slot, is_const });
        cg.record_local(name, slot);
        Ok(slot)
    }

    /// Declare an anonymous temporary variable (used by codegen for internal slots).
    fn declare_temp(&mut self, cg: &mut CodeGen) -> Result<usize, String> {
        let name = format!("__tmp_{}", self.next_slot());
        self.declare(&name, false, cg)
    }

    /// Look up a variable, returning whether it's a local slot or an upvalue index.
    fn lookup(&self, name: &str) -> Option<VarRef> {
        for scope in self.scopes.iter().rev() {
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
        for scope in self.scopes.iter().rev() {
            if let Some(info) = scope.get(name) {
                return info.is_const;
            }
        }
        false
    }

    pub fn cleaup(&mut self) {
        while self.scopes.len() > 1 {
            // keep the outermost/module level vars
            self.scopes.pop();
        }
        self.captures = Vec::new();
    }
}

// ---- Capture analysis for closures ----

/// Result of analysing one function's free variables and nested captures.
#[derive(Debug, Clone)]
struct FnCaptures {
    captures: Vec<String>, // ordered upvalue slots
}

/// Check whether `name` is declared in any active scope (innermost first).
fn is_declared(scopes: &[ScopeSet], name: &str) -> bool {
    scopes.iter().rev().any(|s| s.contains(name))
}

/// Record `name` as a captured free variable (unless it's a builtin or already recorded).
fn record_capture(captures: &mut Vec<String>, name: &str) {
    if !crate::builtin::BUILTIN_FUNCTIONS.contains_key(name) && !captures.iter().any(|c| c == name)
    {
        captures.push(name.to_string());
    }
}
/// Scope-aware capture analysis.
///
/// The analyzer maintains a stack of lexical scopes (a set of names declared in
/// each scope). A reference resolves to the innermost scope that declares it;
/// if no scope declares it (and it isn't a builtin), it becomes a captured
/// upvalue. This correctly handles shadowing — e.g. a `for i` loop variable does
/// not shadow an outer `i` in code that appears after the loop.
type ScopeSet = std::collections::HashSet<String>;

struct FuncRef<'a> {
    export: bool,
    params: &'a [String],
    body: &'a [Stmt],
    caps: FnCaptures,
}
struct CaptureAnalyzer<'a> {
    program: &'a [Stmt],
    captures: HashMap<String, FuncRef<'a>>,
}

impl<'a> CaptureAnalyzer<'a> {
    fn analyze_stmts(
        &mut self,
        fn_name: &String,
        stmts: &'a [Stmt],
        scopes: &mut Vec<ScopeSet>,
        captures: &mut Vec<String>,
    ) {
        for stmt in stmts {
            self.analyze_stmt(fn_name, stmt, scopes, captures);
        }
    }

    fn analyze_stmt(
        &mut self,
        fn_name: &String,
        stmt: &'a Stmt,
        scopes: &mut Vec<ScopeSet>,
        captures: &mut Vec<String>,
    ) {
        match stmt {
            Stmt::Let { name, value, .. } | Stmt::Const { name, value, .. } => {
                // The initializer is evaluated before the binding exists.
                self.analyze_expr(fn_name, value, scopes, captures);
                scopes.last_mut().unwrap().insert(name.clone());
            }
            Stmt::Assign { name, value, .. } => {
                if !is_declared(scopes, name) {
                    record_capture(captures, name);
                }
                self.analyze_expr(fn_name, value, scopes, captures);
            }
            Stmt::FieldAssign { object, value, .. } => {
                self.analyze_expr(fn_name, object, scopes, captures);
                self.analyze_expr(fn_name, value, scopes, captures);
            }
            Stmt::IndexAssign {
                object,
                index,
                value,
                ..
            } => {
                self.analyze_expr(fn_name, object, scopes, captures);
                self.analyze_expr(fn_name, index, scopes, captures);
                self.analyze_expr(fn_name, value, scopes, captures);
            }
            Stmt::If {
                condition,
                then_block,
                else_if_blocks,
                else_block,
                ..
            } => {
                self.analyze_expr(fn_name, condition, scopes, captures);
                scopes.push(ScopeSet::new());
                self.analyze_stmts(fn_name, then_block, scopes, captures);
                scopes.pop();
                for (cond, block) in else_if_blocks {
                    self.analyze_expr(fn_name, cond, scopes, captures);
                    scopes.push(ScopeSet::new());
                    self.analyze_stmts(fn_name, block, scopes, captures);
                    scopes.pop();
                }
                if let Some(block) = else_block {
                    scopes.push(ScopeSet::new());
                    self.analyze_stmts(fn_name, block, scopes, captures);
                    scopes.pop();
                }
            }
            Stmt::For {
                var,
                var2,
                iterable,
                body,
                ..
            } => {
                // The iterable is evaluated before the loop bindings exist.
                self.analyze_expr(fn_name, iterable, scopes, captures);
                scopes.push(ScopeSet::new());
                if !var.is_empty() {
                    scopes.last_mut().unwrap().insert(var.clone());
                }
                if let Some(v2) = var2 {
                    scopes.last_mut().unwrap().insert(v2.clone());
                }
                self.analyze_stmts(fn_name, body, scopes, captures);
                scopes.pop();
            }
            Stmt::Return { value, .. } => {
                if let Some(e) = value {
                    self.analyze_expr(fn_name, e, scopes, captures);
                }
            }
            Stmt::ExprStmt { expr, .. } => self.analyze_expr(fn_name, expr, scopes, captures),
            Stmt::FnDecl {
                name, params, body, ..
            }
            | Stmt::Export {
                name, params, body, ..
            } => {
                scopes.last_mut().unwrap().insert(name.clone());
                let child_name = if fn_name.is_empty() {
                    name.to_owned()
                } else {
                    fn_name.to_owned() + SYMBOL_DELIMITER + name
                };
                let child = self.analyze_fn(&child_name, params, body);
                for cap in &child.captures {
                    if !is_declared(scopes, cap) {
                        record_capture(captures, cap);
                    }
                }
                let export = matches!(stmt, Stmt::Export { .. });
                self.captures.insert(
                    child_name,
                    FuncRef {
                        export,
                        params,
                        body,
                        caps: child,
                    },
                );
            }
            Stmt::Import { names, .. } => {
                for n in names {
                    scopes.last_mut().unwrap().insert(n.clone());
                }
            }
            Stmt::ImportModule { alias, .. } => {
                if !alias.is_empty() {
                    scopes.last_mut().unwrap().insert(alias.clone());
                }
            }
            Stmt::Try {
                try_block,
                catch_block,
                finally_block,
                ..
            } => {
                scopes.push(ScopeSet::new());
                self.analyze_stmts(fn_name, try_block, scopes, captures);
                scopes.pop();
                if let Some((var, block)) = catch_block {
                    scopes.push(ScopeSet::new());
                    if let Some(n) = var {
                        scopes.last_mut().unwrap().insert(n.clone());
                    }
                    self.analyze_stmts(fn_name, block, scopes, captures);
                    scopes.pop();
                }
                if let Some(block) = finally_block {
                    scopes.push(ScopeSet::new());
                    self.analyze_stmts(fn_name, block, scopes, captures);
                    scopes.pop();
                }
            }
            Stmt::Match { value, arms, .. } => {
                // The subject is evaluated before any arm binding exists.
                self.analyze_expr(fn_name, value, scopes, captures);
                for arm in arms {
                    scopes.push(ScopeSet::new());
                    for pattern in &arm.patterns {
                        match pattern {
                            MatchPattern::Wildcard => {}
                            MatchPattern::Binding(name) => {
                                scopes.last_mut().unwrap().insert(name.clone());
                            }
                            MatchPattern::Literal(expr) => {
                                self.analyze_expr(fn_name, expr, scopes, captures)
                            }
                            MatchPattern::Range { start, end, .. } => {
                                self.analyze_expr(fn_name, start, scopes, captures);
                                self.analyze_expr(fn_name, end, scopes, captures);
                            }
                        }
                    }
                    if let Some(guard) = &arm.guard {
                        self.analyze_expr(fn_name, guard, scopes, captures);
                    }
                    self.analyze_stmts(fn_name, &arm.body, scopes, captures);
                    scopes.pop();
                }
            }
            Stmt::Throw { expr, .. } => self.analyze_expr(fn_name, expr, scopes, captures),
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Block { stmts, .. } => {
                scopes.push(ScopeSet::new());
                self.analyze_stmts(fn_name, stmts, scopes, captures);
                scopes.pop();
            }
        }
    }

    fn analyze_expr(
        &mut self,
        fn_name: &String,
        expr: &'a Expr,
        scopes: &mut Vec<ScopeSet>,
        captures: &mut Vec<String>,
    ) {
        match expr {
            Expr::Ident(name) => {
                if !is_declared(scopes, name) {
                    record_capture(captures, name);
                }
            }
            Expr::Binary { left, right, .. } => {
                self.analyze_expr(fn_name, left, scopes, captures);
                self.analyze_expr(fn_name, right, scopes, captures);
            }
            Expr::Unary { operand, .. } => self.analyze_expr(fn_name, operand, scopes, captures),
            // Expr::Await(expr) => self.analyze_expr(expr, scopes, captures),
            Expr::Call { callee, args } | Expr::Yr { callee, args } => {
                self.analyze_expr(fn_name, callee, scopes, captures);
                for a in args {
                    self.analyze_expr(fn_name, a, scopes, captures);
                }
            }
            Expr::ObjectLit(fields) => {
                for (_, v) in fields {
                    self.analyze_expr(fn_name, v, scopes, captures);
                }
            }
            Expr::ArrayLit(elems) => {
                for e in elems {
                    self.analyze_expr(fn_name, e, scopes, captures);
                }
            }
            Expr::FieldAccess { object, .. } => {
                self.analyze_expr(fn_name, object, scopes, captures)
            }
            Expr::IndexAccess { object, index } => {
                self.analyze_expr(fn_name, object, scopes, captures);
                self.analyze_expr(fn_name, index, scopes, captures);
            }
            Expr::Ternary {
                condition,
                then_branch,
                else_branch,
            } => {
                self.analyze_expr(fn_name, condition, scopes, captures);
                self.analyze_expr(fn_name, then_branch, scopes, captures);
                self.analyze_expr(fn_name, else_branch, scopes, captures);
            }
            Expr::Range { start, end, .. } => {
                self.analyze_expr(fn_name, start, scopes, captures);
                self.analyze_expr(fn_name, end, scopes, captures);
            }
            Expr::ListComp {
                expr: inner,
                var,
                var2,
                iterable,
                condition,
                ..
            } => {
                self.analyze_expr(fn_name, iterable, scopes, captures);
                if let Some(cond) = condition {
                    self.analyze_expr(fn_name, cond, scopes, captures);
                }
                scopes.push(ScopeSet::new());
                scopes.last_mut().unwrap().insert(var.clone());
                if let Some(v2) = var2 {
                    scopes.last_mut().unwrap().insert(v2.clone());
                }
                self.analyze_expr(fn_name, inner, scopes, captures);
                scopes.pop();
            }
            Expr::ObjectComp {
                key,
                value,
                var,
                var2,
                iterable,
                condition,
            } => {
                self.analyze_expr(fn_name, iterable, scopes, captures);
                if let Some(cond) = condition {
                    self.analyze_expr(fn_name, cond, scopes, captures);
                }
                scopes.push(ScopeSet::new());
                scopes.last_mut().unwrap().insert(var.clone());
                if let Some(v2) = var2 {
                    scopes.last_mut().unwrap().insert(v2.clone());
                }
                self.analyze_expr(fn_name, key, scopes, captures);
                self.analyze_expr(fn_name, value, scopes, captures);
                scopes.pop();
            }
            Expr::Lambda { name, params, body } => {
                let full_name = if fn_name.is_empty() {
                    name.to_owned()
                } else {
                    fn_name.to_owned() + SYMBOL_DELIMITER + name
                };
                let child = self.analyze_fn(&full_name, params, body);
                for cap in &child.captures {
                    if !is_declared(scopes, cap) {
                        record_capture(captures, cap);
                    }
                }
                self.captures.insert(
                    full_name,
                    FuncRef {
                        export: false,
                        params,
                        body,
                        caps: child,
                    },
                );
            }
            Expr::Await { awaitable } => {
                self.analyze_expr(fn_name, awaitable, scopes, captures);
            }
            _ => {}
        }
    }

    /// Compute the ordered capture list for a function body.
    fn analyze_fn(
        &mut self,
        full_name: &String,
        params: &'a [String],
        body: &'a [Stmt],
    ) -> FnCaptures {
        let mut scopes: Vec<ScopeSet> = vec![params.iter().cloned().collect()];
        let mut captures: Vec<String> = Vec::new();
        self.analyze_stmts(&full_name, body, &mut scopes, &mut captures);
        FnCaptures { captures }
    }

    fn analyze_functions(&mut self) -> &HashMap<String, FuncRef<'a>> {
        let mut scopes: Vec<ScopeSet> = vec![ScopeSet::new()];
        let mut captures: Vec<String> = Vec::new();
        let init_name = "".to_string();
        self.analyze_stmts(&init_name, self.program, &mut scopes, &mut captures);
        &self.captures
    }
}

use crate::assembler::ByteCodeBuilder;
use crate::module::{
    Constant, DebugInfo, ExceptionEntry, ExceptionTable, FUNC_EXPORTED, LocalName, ModuleBuilder,
};
use crate::opcodes::OpCode;

const MODULE_INIT: &str = "__init__@0";
const SYMBOL_DELIMITER: &str = "$";

pub struct CodeGen<'a> {
    mb: &'a mut ModuleBuilder,
    label_counter: usize,
    fn_captures: std::collections::HashMap<String, FnCaptures>,
    /// Current enclosing-function path (outermost first), e.g. ["sqrt"] while
    /// compiling module-level fn `sqrt`, ["sqrt","inner"] inside its nested
    /// `inner`. Empty while generating the module-level (`__init__@0`) code.
    scope_path: Vec<String>,
    // per-function state
    bc: ByteCodeBuilder,
    /// (position in bytecode where u32 offset lives, label name)
    patches: Vec<(usize, String)>,
    /// label name -> bytecode offset
    labels: std::collections::HashMap<String, u32>,
    /// Exception table entries built during compilation of the current function.
    exn_entries: Vec<ExceptionEntry>,
    /// Current try-nesting depth inside the current function.
    try_depth: u32,
    /// Named locals discovered while compiling the current function.
    local_names: Vec<LocalName>,
    /// Upvalue names (in index order) for the current function.
    upvalue_names: Vec<String>,
}

impl<'a> CodeGen<'a> {
    pub fn new(mb: &'a mut ModuleBuilder) -> Self {
        CodeGen {
            mb,
            label_counter: 0,
            fn_captures: std::collections::HashMap::new(),
            scope_path: Vec::new(),
            bc: ByteCodeBuilder::new(),
            patches: Vec::new(),
            labels: std::collections::HashMap::new(),
            exn_entries: Vec::new(),
            try_depth: 0,
            local_names: Vec::new(),
            upvalue_names: Vec::new(),
        }
    }

    /// Record a named local starting at the current instruction pointer. The
    /// live range is closed when the declaring block is popped (or, for
    /// function-level bindings, when the function is finished).
    fn record_local(&mut self, name: &str, slot: usize) {
        if name.starts_with("__tmp_") {
            return; // compiler-internal temporaries are not user variables
        }
        self.local_names.push(LocalName {
            slot: slot as u32,
            start_ip: self.bc.len() as u32,
            end_ip: u32::MAX,
            name: name.to_string(),
        });
    }

    /// Close the live range of the most recent open local in `slot`.
    fn close_local(&mut self, slot: usize, end_ip: u32) {
        if let Some(l) = self
            .local_names
            .iter_mut()
            .rev()
            .find(|l| l.slot as usize == slot && l.end_ip == u32::MAX)
        {
            l.end_ip = end_ip;
        }
    }

    /// Close every still-open local at the end of the current function.
    fn finalize_locals(&mut self) {
        let end = self.bc.len() as u32;
        for l in &mut self.local_names {
            if l.end_ip == u32::MAX {
                l.end_ip = end;
            }
        }
    }

    /// Snapshot the current function's debug information.
    fn take_debug_info(&mut self) -> DebugInfo {
        DebugInfo {
            locals: std::mem::take(&mut self.local_names),
            upvalues: std::mem::take(&mut self.upvalue_names),
        }
    }

    /// Fully-qualified name of a function nested in the *current* function body.
    /// - inside module-level code: prefixed with the `__init__@0` container;
    /// - inside a regular function: the enclosing chain joined with `$`, plus
    ///   the function's own name.
    fn full_fn_name(&self, name: &str) -> String {
        let mut parts = self.scope_path.clone();
        parts.push(name.to_string());
        parts.join("$")
    }

    // ---- helpers ----

    fn new_label(&mut self, prefix: &str) -> String {
        let label = format!("__{}{}", prefix, self.label_counter);
        self.label_counter += 1;
        label
    }

    fn emit_label(&mut self, name: &str) -> u32 {
        let off = self.bc.len() as u32;
        self.labels.insert(name.to_string(), off);
        off
    }

    /// Emit a constant-loading instruction.
    ///
    /// Small non-negative integers (`0..=9`) and booleans use the dedicated
    /// single-byte opcodes (`const_0`..`const_9`, `const_true`/`const_false`),
    /// avoiding the 5-byte `CONST <pool_idx>` form. Every other constant is
    /// interned in the pool and loaded with `CONST`.
    fn emit_const(&mut self, c: Constant) {
        match c {
            Constant::Integer(n @ 0..=9) => self.bc.const_small_int(n as u8),
            Constant::Bool(true) => self.bc.const_true(),
            Constant::Bool(false) => self.bc.const_false(),
            other => {
                let idx = self.mb.add_constant(other);
                self.bc.const_idx(idx as u32);
            }
        }
    }

    /// Append an implicit `return null` when a function body can fall off the
    /// end without returning. Bodies already ending in `RET`/`HALT` are left
    /// untouched. Called for module init, `fn`/`export fn` bodies and lambdas.
    fn emit_implicit_return(&mut self) {
        let terminated = matches!(
            self.bc.last_opcode(),
            Some(OpCode::RET) | Some(OpCode::HALT)
        );
        if !terminated {
            self.bc.const_null();
            self.bc.ret();
        }
    }

    fn emit_jmp_to_label<F>(&mut self, label: &str, jmper: F)
    where
        F: Fn(&mut CodeGen, u32),
    {
        if let Some(&offset) = self.labels.get(label) {
            jmper(self, offset);
        } else {
            let pos = self.bc.len() + 1; // +1: after the JMP opcode byte
            self.patches.push((pos, label.to_string()));
            jmper(self, 0);
        }
    }

    fn emit_jmp(&mut self, label: &str) {
        self.emit_jmp_to_label(label, |cg, offset| {
            cg.bc.jmp(offset);
        });
    }

    fn emit_call_finally(&mut self, label: &str) {
        self.emit_jmp_to_label(label, |cg, offset| {
            cg.bc.call_finally(offset);
        });
    }

    fn emit_jz(&mut self, label: &str) {
        self.emit_jmp_to_label(label, |cg, offset| {
            cg.bc.jz(offset);
        });
    }

    fn resolve_patches(&mut self) -> Result<(), String> {
        for (pos, label) in std::mem::take(&mut self.patches) {
            let offset = *self
                .labels
                .get(&label)
                .ok_or_else(|| format!("Undefined label '{}'", label))?;
            self.bc.code[pos..pos + 4].copy_from_slice(&offset.to_le_bytes());
        }
        Ok(())
    }

    fn reset_for_function(&mut self) {
        self.bc = ByteCodeBuilder::new();
        self.patches.clear();
        self.labels.clear();
        self.exn_entries.clear();
        self.try_depth = 0;
        self.label_counter = 0;
        self.local_names.clear();
        self.upvalue_names.clear();
    }

    pub fn extend_module(
        &mut self,
        stmts: &[Stmt],
        mut scope: Scope,
        new_idx: &mut usize,
    ) -> Result<Scope, String> {
        let mut ca = CaptureAnalyzer {
            program: stmts,
            captures: HashMap::new(),
        };
        let fns = ca.analyze_functions();
        let analyses: HashMap<String, FnCaptures> = fns
            .iter()
            .map(|(full_name, f)| {
                let i = self
                    .mb
                    .get_or_add_function(full_name.as_str(), f.caps.captures.len() as u32);
                if f.export {
                    self.mb.set_function_flags(i, FUNC_EXPORTED);
                }
                (full_name.clone(), f.caps.clone())
            })
            .collect();

        self.fn_captures = analyses;

        {
            for (full_name, f) in fns {
                let idx = self.mb.func_name_to_idx.get(full_name).unwrap();
                self.compile_fn_def(full_name, full_name, *idx, f.params, f.body, &f.caps)?;
            }

            self.reset_for_function();
            self.gen_stmts(stmts, &mut scope)?;
            self.emit_implicit_return();

            self.resolve_patches()?;
            self.finalize_locals();

            let exn_table = ExceptionTable {
                entries: std::mem::take(&mut self.exn_entries),
            };

            // compile the input into a separate funciton
            let idx = self.mb.add_function(
                format!("<REPL>{}", self.mb.module.functions.len()).as_str(),
                0,
            );
            *new_idx = idx;

            let code = std::mem::take(&mut self.bc.code);
            let lines = std::mem::take(&mut self.bc.line_entries);
            let debug_info = self.take_debug_info();
            self.mb
                .finish_function_with_debug(idx, code, exn_table, lines, debug_info);
        }

        Ok(scope)
    }

    pub fn generate(&mut self, program: &[Stmt]) -> Result<Scope, String> {
        let mut ca = CaptureAnalyzer {
            program,
            captures: HashMap::new(),
        };
        let fns = ca.analyze_functions();

        let analyses: HashMap<String, FnCaptures> = fns
            .iter()
            .map(|(full_name, f)| {
                let i = self
                    .mb
                    .get_or_add_function(full_name.as_str(), f.caps.captures.len() as u32);
                if f.export {
                    self.mb.set_function_flags(i, FUNC_EXPORTED);
                }
                (full_name.clone(), f.caps.clone())
            })
            .collect();

        self.fn_captures = analyses;

        // Compile each user function
        for (full_name, f) in fns {
            let idx = self.mb.func_name_to_idx.get(full_name).unwrap();
            self.compile_fn_def(full_name, full_name, *idx, f.params, f.body, &f.caps)?;
        }

        // Compile the module-level code into `__init__@0`.
        let init_idx = self.mb.add_function(MODULE_INIT, 0);
        let s = self.compile_fn_def(
            "",
            MODULE_INIT,
            init_idx,
            &[],
            program,
            &FnCaptures {
                captures: Vec::new(),
            },
        )?;

        Ok(s)
    }

    fn compile_fn_def(
        &mut self,
        scoped_name: &str,
        fn_name: &str,
        idx: usize,
        params: &[String],
        body: &[Stmt],
        a: &FnCaptures,
    ) -> Result<Scope, String> {
        // Set the scope path from the fully-qualified name so that nested
        // functions compile with the right `$`-joined chain.
        let saved_path = self.scope_path.clone();
        self.scope_path = if scoped_name.is_empty() {
            Vec::new()
        } else {
            scoped_name
                .split(SYMBOL_DELIMITER)
                .map(|s| s.to_string())
                .collect()
        };

        self.reset_for_function();
        self.upvalue_names = a.captures.clone();
        self.mb.module.functions[idx].num_args = params.len() as u32;

        let mut fs = Scope::new(fn_name, params, body, self)?;

        fs.captures = a.captures.clone();
        for (slot, param) in params.iter().enumerate() {
            self.local_names.push(LocalName {
                slot: slot as u32,
                start_ip: 0,
                end_ip: u32::MAX,
                name: param.clone(),
            });
        }
        self.gen_stmts(body, &mut fs)?;
        self.emit_implicit_return();

        self.resolve_patches()?;
        self.finalize_locals();

        let exn_table = ExceptionTable {
            entries: std::mem::take(&mut self.exn_entries),
        };
        let code = std::mem::take(&mut self.bc.code);
        let lines = std::mem::take(&mut self.bc.line_entries);
        let debug_info = self.take_debug_info();
        self.mb
            .finish_function_with_debug(idx, code, exn_table, lines, debug_info);

        // Restore scope path
        self.scope_path = saved_path;
        Ok(fs)
    }

    // ---- Statement emission ----

    fn gen_stmts(&mut self, stmts: &[Stmt], scope: &mut Scope) -> Result<(), String> {
        for stmt in stmts {
            self.gen_stmt(stmt, scope)?;
        }
        Ok(())
    }

    fn gen_closure(&mut self, name: &String, scope: &mut Scope) -> Result<(), String> {
        let scoped_fn = self.full_fn_name(name);
        let caps = self
            .fn_captures
            .get(&scoped_fn)
            .ok_or_else(|| format!("function not defined: {}", &scoped_fn))?;
        let fn_idx = self.mb.get_function(&scoped_fn)?;
        let fn_pool_idx = self.mb.add_constant(Constant::Function(fn_idx as u32)) as u32;

        let mut descriptors: Vec<(bool, u32)> = Vec::new();
        for cap_name in &caps.captures {
            match scope.lookup(cap_name) {
                Some(VarRef::Local(s)) => descriptors.push((true, s as u32)),
                Some(VarRef::Upvalue(uv)) => descriptors.push((false, uv as u32)),
                None => {
                    return Err(format!(
                        "Captured variable '{}' not found in scope of '{}'",
                        cap_name, name
                    ));
                }
            }
        }
        self.bc.closure(fn_pool_idx, &descriptors);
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
            Stmt::Match { line, .. } => *line,
            Stmt::Block { line, .. } => *line,
        };
        self.bc.mark_line(stmt_line as u32);
        match stmt {
            Stmt::Let { name, value, .. } => {
                self.gen_expr(value, scope)?;
                let slot = scope.declare(name, false, self)? as u32;
                self.bc.store(slot);
            }
            Stmt::Const { name, value, .. } => {
                self.gen_expr(value, scope)?;
                let slot = scope.declare(name, true, self)? as u32;
                self.bc.store(slot);
            }
            Stmt::Assign { name, value, .. } => {
                let vr = scope
                    .lookup(name)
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
            Stmt::FieldAssign {
                object,
                field,
                value,
                ..
            } => {
                self.gen_expr(object, scope)?;
                self.emit_const(Constant::String(field.clone()));
                self.gen_expr(value, scope)?;
                self.bc.set_attr();
            }
            Stmt::IndexAssign {
                object,
                index,
                value,
                ..
            } => {
                self.gen_expr(object, scope)?;
                self.gen_expr(index, scope)?;
                self.gen_expr(value, scope)?;
                self.bc.set_attr();
            }
            Stmt::If {
                condition,
                then_block,
                else_if_blocks,
                else_block,
                ..
            } => {
                let end_label = self.new_label("if_end_");
                let mut next_label = self.new_label("if_elif_");

                self.gen_expr(condition, scope)?;
                self.emit_jz(&next_label);
                scope.push(BlockScopeType::If);
                self.gen_stmts(then_block, scope)?;
                scope.pop(self);
                self.emit_jmp(&end_label);

                for (cond, block) in else_if_blocks {
                    self.emit_label(&next_label);
                    next_label = self.new_label("if_elif_");
                    self.gen_expr(cond, scope)?;
                    self.emit_jz(&next_label);
                    scope.push(BlockScopeType::ElseIf);
                    self.gen_stmts(block, scope)?;
                    scope.pop(self);
                    self.emit_jmp(&end_label);
                }
                self.emit_label(&next_label);
                if let Some(block) = else_block {
                    scope.push(Else);
                    self.gen_stmts(block, scope)?;
                    scope.pop(self);
                }
                self.emit_label(&end_label);
            }
            Stmt::For {
                var,
                var2,
                iterable,
                body,
                ..
            } => {
                let start_label = self.new_label("loop_start_");
                let cont_label = self.new_label("loop_cont_");
                let end_label = self.new_label("loop_end_");

                scope.push(BlockScopeType::Loop {
                    cont_label: cont_label.clone(),
                    blk_label: end_label.clone(),
                });

                if var.is_empty() {
                    // Infinite loop: `for { ... }`
                    self.emit_label(&start_label);
                    self.gen_stmts(body, scope)?;
                    self.emit_label(&cont_label);
                    self.emit_jmp(&start_label);
                    self.emit_label(&end_label);
                } else {
                    let v2 = if let Some(v) = var2 { v } else { "_" };

                    let obj_slot = scope.declare_temp(self)? as u32;
                    let it_slot = scope.declare_temp(self)? as u32;
                    // let item_slot = scope.declare_temp(self)? as u32;
                    let it_next_slot = scope.declare_temp(self)? as u32;
                    let v1_slot = scope.declare(var, false, self)? as u32;
                    let v2_slot = scope.declare(v2, false, self)? as u32;

                    self.gen_expr(iterable, scope)?;
                    self.bc.dup();
                    self.bc.store(obj_slot);
                    self.bc.iter_new();
                    self.bc.store(it_slot);

                    self.bc.load(it_slot);
                    self.emit_const(Constant::String("$next".to_string())); //iterator.$next()
                    self.bc.get_attr();
                    self.bc.store(it_next_slot);

                    self.emit_label(&start_label);
                    self.bc.load(it_next_slot);
                    self.bc.call(0, false);
                    // stack: exhausted indicator followed by pos/key & value
                    self.emit_jz(&end_label);


                    // self.bc.store(item_slot);
                    // self.bc.load(item_slot);
                    // self.emit_jz(&end_label);

                    // self.bc.load(item_slot);
                    // self.emit_const(Constant::Integer(0));
                    // self.bc.get_attr();

                    self.bc.store(v1_slot);

                    // self.bc.load(item_slot);
                    // self.emit_const(Constant::Integer(1));
                    // self.bc.get_attr();
                    self.bc.store(v2_slot);

                    self.gen_stmts(body, scope)?;
                    self.emit_label(&cont_label);
                    self.emit_jmp(&start_label);

                    self.emit_label(&end_label);
                }

                scope.pop(self);
            }
            Stmt::Return { value: expr, .. } => {
                match expr {
                    Some(e) => {
                        self.gen_expr(e, scope)?;
                    }
                    None => {
                        self.bc.const_null();
                    }
                }

                let mut finals = vec![];
                for s in scope.scopes.iter().rev() {
                    if let BlockScopeType::Try { fin_label } | BlockScopeType::Catch { fin_label } =
                        &s.typ
                        && fin_label.is_some()
                    {
                        finals.push(fin_label.clone().unwrap());
                    }
                }
                if !finals.is_empty() {
                    finals.iter().for_each(|f| {
                        self.emit_call_finally(f);
                    });
                }
                self.bc.ret();
            }
            Stmt::Break { .. } => {
                let mut finals = vec![];
                let mut bi: usize = 0;
                let mut bl = None;
                for s in scope.scopes.iter().rev() {
                    if let BlockScopeType::Loop { ref blk_label, .. } = s.typ {
                        // break the inner most loop
                        bi = s.start_slot;
                        bl = Some(blk_label);
                        break;
                    }
                    if let BlockScopeType::Try { fin_label } | BlockScopeType::Catch { fin_label } =
                        &s.typ
                        && fin_label.is_some()
                    {
                        finals.push(fin_label.clone().unwrap());
                    }
                }
                if bl.is_none() {
                    return Err(format!("'break' outside of loop at line {}", stmt_line));
                }
                if !finals.is_empty() {
                    finals.iter().for_each(|f| {
                        self.emit_call_finally(f);
                    });
                }
                self.bc.exit_block(bi as u32);
                self.emit_jmp(bl.unwrap());
            }
            Stmt::Continue { .. } => {
                let mut finals = vec![];
                let mut bi: usize = 0;
                let mut cl = None;
                for s in scope.scopes.iter().rev() {
                    if let BlockScopeType::Loop { ref cont_label, .. } = s.typ {
                        // break the inner most loop
                        cl = Some(cont_label);
                        break;
                    }
                    bi = s.start_slot;
                    if let BlockScopeType::Try { fin_label } | BlockScopeType::Catch { fin_label } =
                        &s.typ
                        && fin_label.is_some()
                    {
                        finals.push(fin_label.clone().unwrap());
                    }
                }
                if cl.is_none() {
                    return Err(format!("'continue' outside of loop at line[{}]", stmt_line));
                }
                if !finals.is_empty() {
                    finals.iter().for_each(|f| {
                        self.emit_call_finally(f);
                    });
                }
                self.bc.exit_block(bi as u32);
                self.emit_jmp(cl.unwrap());
            }
            Stmt::ExprStmt { expr, .. } => {
                self.gen_expr(expr, scope)?;
                self.bc.pop(); // discard
            }
            Stmt::FnDecl {
                name,
                params: _,
                body: _,
                ..
            } => {
                let slot = scope.declare(name, true, self)? as u32;
                self.gen_closure(name, scope)?;
                self.bc.store(slot);
            }
            Stmt::Export {
                name,
                params: _,
                body: _,
                ..
            } => {
                let slot = scope.declare(name, true, self)? as u32;
                self.gen_closure(name, scope)?;
                self.bc.store(slot);
            }
            Stmt::Import { names, module, .. } => {
                // Generate code to load the module and extract each imported name.
                let module_name_idx = self.mb.add_constant(Constant::String(module.clone())) as u32;
                self.bc.load_module(module_name_idx);
                // For each imported name, extract from the module via GET_ATTR.
                for name in names {
                    self.bc.dup();
                    self.emit_const(Constant::String(name.clone()));
                    self.bc.get_attr();
                    let slot = scope.declare(name, true, self)? as u32;
                    self.bc.store(slot);
                }
                self.bc.pop(); // pop the ModuleRef
            }
            Stmt::ImportModule { path, alias, .. } => {
                // import "path" as alias → LOAD_MODULE, store ModuleRef as local.
                let module_name_idx = self.mb.add_constant(Constant::String(path.clone())) as u32;
                self.bc.load_module(module_name_idx);
                let slot = scope.declare(&alias, true, self)? as u32;
                self.bc.store(slot);
            }
            Stmt::Try {
                try_block,
                catch_block,
                finally_block,
                ..
            } => {
                let after_label = self.new_label("try_after_");
                let catch_label = if catch_block.is_some() {
                    Some(self.new_label("try_catch_"))
                } else {
                    None
                };
                let finally_label = if finally_block.is_some() {
                    Some(self.new_label("try_finally_"))
                } else {
                    None
                };

                let outer_start = self.bc.len() as u32;
                let inner_start = outer_start;
                let outer_depth = self.try_depth;
                let inner_depth = outer_depth + 1;

                let levels: u32 = if catch_label.is_some() && finally_label.is_some() {
                    2
                } else {
                    1
                };
                self.try_depth += levels;

                scope.push(BlockScopeType::Try {
                    fin_label: finally_label.clone(),
                });
                self.gen_stmts(try_block, scope)?;
                scope.pop(self);

                let inner_end = self.bc.len() as u32;

                if let Some(ref fl) = finally_label {
                    self.emit_jmp(fl);
                } else if catch_label.is_some() {
                    self.emit_jmp(&after_label);
                }

                if let Some(ref cl) = catch_label {
                    let (var_name, catch_body) = catch_block.as_ref().unwrap();
                    self.emit_label(cl);
                    scope.push(BlockScopeType::Catch {
                        fin_label: finally_label.clone(),
                    });
                    if let Some(n) = var_name {
                        let slot = scope.declare(n, false, self)? as u32;
                        self.bc.store(slot);
                    } else {
                        self.bc.pop();
                    }
                    self.gen_stmts(catch_body, scope)?;
                    scope.pop(self);
                    if let Some(ref fl) = finally_label {
                        self.emit_jmp(fl);
                    }
                }

                let outer_end = self.bc.len() as u32;

                if let Some(finally_body) = finally_block {
                    self.emit_label(&finally_label.as_ref().unwrap());
                    scope.push(BlockScopeType::Finally);
                    self.gen_stmts(finally_body, scope)?;
                    scope.pop(self);
                    let pos = self.bc.len() + 1;
                    self.patches.push((pos, after_label.clone()));
                    self.bc.exit_finally(0);
                }
                let final_end = self.emit_label(&after_label);
                if levels == 2 {
                    self.exn_entries.push(ExceptionEntry {
                        start_ip: inner_start,
                        end_ip: inner_end,
                        catch_ip: catch_label
                            .as_ref()
                            .and_then(|l| self.labels.get(l).copied()),
                        finally_ip: None,
                        depth: inner_depth,
                    });
                    self.exn_entries.push(ExceptionEntry {
                        start_ip: outer_start,
                        end_ip: outer_end,
                        catch_ip: None,
                        finally_ip: finally_label
                            .as_ref()
                            .map(|l| (self.labels.get(l).copied().unwrap(), final_end)),
                        depth: outer_depth,
                    });
                } else {
                    self.exn_entries.push(ExceptionEntry {
                        start_ip: inner_start,
                        end_ip: inner_end,
                        catch_ip: catch_label
                            .as_ref()
                            .and_then(|l| self.labels.get(l).copied()),
                        finally_ip: if catch_label.is_none() {
                            finally_label
                                .as_ref()
                                .map(|l| (self.labels.get(l).copied().unwrap(), final_end))
                        } else {
                            None
                        },
                        depth: outer_depth,
                    });
                }
                self.try_depth -= levels;
            }
            Stmt::Throw { expr, .. } => {
                self.gen_expr(expr, scope)?;
                self.bc.throw();
            }
            Stmt::Match { value, arms, .. } => {
                self.gen_match(value, arms, scope)?;
            }
            Stmt::Block { stmts, .. } => {
                scope.push(BlockScopeType::Block);
                self.gen_stmts(stmts, scope)?;
                scope.pop(self);
            }
        }
        Ok(())
    }

    /// Compile a `match` statement.
    ///
    /// The subject is evaluated once into a temp slot; every arm then reloads it
    /// for its pattern tests. Arms are tried in source order and the first one
    /// whose patterns (and guard, if any) match runs; if none match, control
    /// falls through to the statement after the `match`.
    fn gen_match(
        &mut self,
        value: &Expr,
        arms: &[MatchArm],
        scope: &mut Scope,
    ) -> Result<(), String> {
        scope.push(BlockScopeType::Match);
        let subject_slot = scope.declare_temp(self)? as u32;
        self.gen_expr(value, scope)?;
        self.bc.store(subject_slot);

        let end_label = self.new_label("match_end_");

        for arm in arms {
            let next_arm = self.new_label("match_arm_");
            let matched = self.new_label("match_hit_");
            scope.push(BlockScopeType::MatchArm);

            let last_idx = arm.patterns.len().saturating_sub(1);
            for (i, pattern) in arm.patterns.iter().enumerate() {
                // A successful non-final pattern jumps to the arm body, so that
                // `1 | 2 | 3 => ...` does not fall through into the next test.
                // Failure jumps to the next pattern (or past the arm entirely
                // for the final pattern).
                let is_last = i == last_idx;
                let fail = if is_last {
                    next_arm.clone()
                } else {
                    self.new_label("match_pat_")
                };

                match pattern {
                    MatchPattern::Wildcard => {}
                    MatchPattern::Binding(name) => {
                        let slot = scope.declare(name, false, self)? as u32;
                        self.bc.load(subject_slot);
                        self.bc.store(slot);
                    }
                    MatchPattern::Literal(lit) => {
                        self.bc.load(subject_slot);
                        self.gen_expr(lit, scope)?;
                        self.bc.eq();
                        self.emit_jz(&fail);
                    }
                    MatchPattern::Range {
                        start,
                        end,
                        inclusive,
                    } => {
                        // Lower bound: subject >= start  →  !(subject < start)
                        self.bc.load(subject_slot);
                        self.gen_expr(start, scope)?;
                        self.bc.lt();
                        self.emit_const(Constant::Bool(false));
                        self.bc.eq();
                        self.emit_jz(&fail);

                        // Upper bound.
                        if *inclusive {
                            // subject <= end  →  !(end < subject)
                            self.gen_expr(end, scope)?;
                            self.bc.load(subject_slot);
                            self.bc.lt();
                            self.emit_const(Constant::Bool(false));
                            self.bc.eq();
                        } else {
                            // subject < end
                            self.bc.load(subject_slot);
                            self.gen_expr(end, scope)?;
                            self.bc.lt();
                        }
                        self.emit_jz(&fail);
                    }
                }

                if !is_last {
                    // Pattern matched (or bound) — run the body.
                    self.emit_jmp(&matched);
                    self.emit_label(&fail);
                }
            }
            self.emit_label(&matched);

            if let Some(guard) = &arm.guard {
                self.gen_expr(guard, scope)?;
                self.emit_jz(&next_arm);
            }

            self.gen_stmts(&arm.body, scope)?;
            scope.pop(self);

            self.emit_jmp(&end_label);
            self.emit_label(&next_arm);
        }

        self.emit_label(&end_label);
        scope.pop(self);
        Ok(())
    }

    // ---- Expression emission ----

    fn gen_expr(&mut self, expr: &Expr, scope: &mut Scope) -> Result<(), String> {
        match expr {
            Expr::IntLit(n) => {
                self.emit_const(Constant::Integer(*n));
            }
            Expr::FloatLit(f) => {
                self.emit_const(Constant::Float(*f));
            }
            Expr::StringLit(s) => {
                self.emit_const(Constant::String(s.clone()));
            }
            Expr::CharLit(c) => {
                self.bc.const_char(*c);
            }
            Expr::NullLit => {
                self.bc.const_null();
            }
            Expr::BoolLit(b) => {
                self.emit_const(Constant::Bool(*b));
            }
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
                        if crate::builtin::BUILTIN_FUNCTIONS.contains_key(name.as_str()) {
                            let native_name = name.clone();
                            let fn_idx = self.mb.get_or_add_function(&native_name, 0);
                            self.mb.module.functions[fn_idx].flags |= crate::module::FUNC_NATIVE;
                            let fn_pool_idx =
                                self.mb.add_constant(Constant::Function(fn_idx as u32)) as u32;
                            self.bc.const_idx(fn_pool_idx);
                        } else {
                            return Err(format!("Undefined variable '{}'", name));
                        }
                    }
                }
            }
            Expr::Binary { op, left, right } => {
                match op {
                    BinOp::Add => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.add();
                    }
                    BinOp::Sub => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.sub();
                    }
                    BinOp::Mul => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.mul();
                    }
                    BinOp::Div => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.div();
                    }
                    BinOp::Mod => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.modulo();
                    }
                    BinOp::Eq => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.eq();
                    }
                    BinOp::NotEq => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.eq();
                        self.emit_const(Constant::Bool(false));
                        self.bc.eq();
                    }
                    BinOp::Lt => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.lt();
                    }
                    BinOp::Gt => {
                        self.gen_expr(right, scope)?;
                        self.gen_expr(left, scope)?;
                        self.bc.lt();
                    }
                    BinOp::GtEq => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.lt();
                        self.bc.const_false();
                        self.bc.eq();
                    }
                    BinOp::LtEq => {
                        self.gen_expr(right, scope)?;
                        self.gen_expr(left, scope)?;
                        self.bc.lt();
                        self.bc.const_false();
                        self.bc.eq();
                    }
                    BinOp::BitAnd => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.bit_and();
                    }
                    BinOp::BitOr => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.bit_or();
                    }
                    BinOp::BitXor => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.bit_xor();
                    }
                    BinOp::Shl => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.shl();
                    }
                    BinOp::Shr => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.shr();
                    }
                    BinOp::LogShr => {
                        self.gen_expr(left, scope)?;
                        self.gen_expr(right, scope)?;
                        self.bc.lshr();
                    }
                    BinOp::And => {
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
                    BinOp::Or => {
                        // Short-circuit: left || right
                        // If left is truthy, skip right and return left.
                        self.gen_expr(left, scope)?;
                        self.bc.dup();
                        let eval_right = self.new_label("sc_or_right_");
                        let end_label = self.new_label("sc_or_end_");
                        self.emit_jz(&eval_right); // if falsy → evaluate right
                        // truthy path: stack has [a], keep it and skip right
                        self.emit_jmp(&end_label);
                        self.emit_label(&eval_right);
                        self.bc.pop(); // discard falsy left
                        self.gen_expr(right, scope)?;
                        self.emit_label(&end_label);
                    }
                }
            }
            Expr::Unary { op, operand } => match op {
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
                    self.emit_const(Constant::Bool(false));
                    self.bc.eq();
                }
            },
            Expr::Ternary {
                condition,
                then_branch,
                else_branch,
            } => {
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
            Expr::Call { callee, args } | Expr::Yr { callee, args } => {
                let is_yr = match expr {
                    Expr::Call { .. } => false,
                    Expr::Yr { .. } => true,
                    _ => unreachable!(),
                };
                // If callee is a simple Ident, use the existing name-resolution path.
                if let Expr::Ident(name) = callee.as_ref() {
                    for arg in args {
                        self.gen_expr(arg, scope)?;
                    }
                    match scope.lookup(name) {
                        Some(VarRef::Local(slot)) => {
                            self.bc.load(slot as u32);
                            self.bc.call(args.len() as u32, is_yr);
                        }
                        Some(VarRef::Upvalue(idx)) => {
                            self.bc.load_upvalue(idx as u32);
                            self.bc.call(args.len() as u32, is_yr);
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
                                    let pool_idx =
                                        self.mb.add_constant(Constant::Function(fn_idx as u32))
                                            as u32;
                                    self.bc.const_idx(pool_idx);
                                    self.bc.call(args.len() as u32, is_yr);
                                    found = true;
                                    break;
                                }
                            }
                            if !found {
                                if crate::builtin::BUILTIN_FUNCTIONS.contains_key(name.as_str()) {
                                    // Register the native stub under its plain name
                                    let native_name = name.clone();
                                    let fn_idx = self.mb.get_or_add_function(&native_name, 0);
                                    self.mb.module.functions[fn_idx].flags |=
                                        crate::module::FUNC_NATIVE;
                                    let pool_idx =
                                        self.mb.add_constant(Constant::Function(fn_idx as u32))
                                            as u32;
                                    self.bc.const_idx(pool_idx);
                                    self.bc.call(args.len() as u32, is_yr);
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
                    self.bc.call(args.len() as u32, is_yr);
                }
            }
            Expr::Await { awaitable } => {
                self.gen_expr(awaitable, scope)?;
                self.bc.await_yr();
            }
            Expr::ObjectLit(fields) => {
                self.bc.new_obj();
                for (key, value) in fields {
                    self.bc.dup();
                    // if key is given as an ident which wasn't defined, then convert it to a string literal
                    let mut k = key.clone();
                    match key {
                        Expr::Ident(n) => {
                            if scope.lookup(n).is_none() {
                                k = Expr::StringLit(n.clone());
                            }
                        }
                        _ => {}
                    }
                    self.gen_expr(&k, scope)?;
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
            Expr::ListComp {
                expr,
                var,
                var2,
                iterable,
                condition,
            } => {
                scope.push(BlockScopeType::Block);
                self.bc.new_array(0);
                let result_slot = scope.declare_temp(self)? as u32;
                self.bc.store(result_slot);

                let loop_label = self.new_label("lc_loop_");
                let end_label = self.new_label("lc_end_");
                let skip_label = if condition.is_some() {
                    Some(self.new_label("lc_skip_"))
                } else {
                    None
                };

                let v2 = if let Some(v) = var2 { v } else { "_" };

                let obj_slot = scope.declare_temp(self)? as u32;
                let it_slot = scope.declare_temp(self)? as u32;
                let it_next_slot = scope.declare_temp(self)? as u32;
                // let item_slot = scope.declare_temp(self)? as u32;
                let v1_slot = scope.declare(var, false, self)? as u32;
                let v2_slot = scope.declare(v2, false, self)? as u32;

                // Evaluate the iterable first so a loop variable shadowing an
                // outer name can't leak into the iterable expression.
                self.gen_expr(iterable, scope)?;
                self.bc.dup();
                self.bc.store(obj_slot);
                self.bc.iter_new();
                self.bc.store(it_slot);
                
                self.bc.load(it_slot);
                self.emit_const(Constant::String("$next".to_string())); //iterator.$next()
                self.bc.get_attr();
                self.bc.store(it_next_slot);

                self.emit_label(&loop_label);
                self.bc.load(it_next_slot);
                self.bc.call(0, false);


                // self.bc.store(item_slot);
                // self.bc.load(item_slot);
                self.emit_jz(&end_label);



                // self.bc.load(item_slot);
                // self.emit_const(Constant::Integer(0));
                // self.bc.get_attr();
                self.bc.store(v1_slot);

                // self.bc.load(item_slot);
                // self.emit_const(Constant::Integer(1));
                // self.bc.get_attr();
                self.bc.store(v2_slot);

                if let Some(cond) = condition {
                    self.gen_expr(cond, scope)?;
                    self.emit_jz(&skip_label.clone().unwrap());
                }

                self.gen_expr(expr, scope)?;

                // load the push() method
                self.bc.load(result_slot);
                self.emit_const(Constant::String("push".to_string())); //Array.push()
                self.bc.get_attr();
                self.bc.call(1, false);

                self.bc.store(result_slot); // push returns self

                if let Some(ref label) = skip_label {
                    self.emit_label(label);
                }
                self.emit_jmp(&loop_label);
                self.emit_label(&end_label);

                self.bc.load(result_slot);
                scope.pop(self);
            }
            Expr::ObjectComp {
                key,
                value,
                var,
                var2,
                iterable,
                condition,
            } => {
                scope.push(BlockScopeType::Block);
                // Create empty object
                self.bc.new_obj();
                let result_slot = scope.declare_temp(self)? as u32;
                self.bc.store(result_slot);

                let loop_label = self.new_label("oc_loop_");
                let end_label = self.new_label("oc_end_");
                let skip_label = if condition.is_some() {
                    Some(self.new_label("oc_skip_"))
                } else {
                    None
                };

                let v2 = if let Some(v) = var2 { v } else { "_" };

                let obj_slot = scope.declare_temp(self)? as u32;
                let it_slot = scope.declare_temp(self)? as u32;
                let it_next_slot = scope.declare_temp(self)? as u32;
                // let item_slot = scope.declare_temp(self)? as u32;
                let v1_slot = scope.declare(var, false, self)? as u32;
                let v2_slot = scope.declare(v2, false, self)? as u32;

                // Evaluate the iterable first so a loop variable shadowing an
                // outer name can't leak into the iterable expression.
                self.gen_expr(iterable, scope)?;
                self.bc.dup();
                self.bc.store(obj_slot);
                self.bc.iter_new();
                self.bc.store(it_slot);

                self.bc.load(it_slot);
                self.emit_const(Constant::String("$next".to_string())); //iterator.$next()
                self.bc.get_attr();
                self.bc.store(it_next_slot);

                self.emit_label(&loop_label);
                self.bc.load(it_next_slot);
                // self.emit_const(Constant::String("$next".to_string())); //iterator.$next()
                // self.bc.get_attr();
                self.bc.call(0, false);

                // self.bc.store(item_slot);
                // self.bc.load(item_slot);
                self.emit_jz(&end_label);

                // self.bc.load(item_slot);
                // self.emit_const(Constant::Integer(0));
                // self.bc.get_attr();
                self.bc.store(v1_slot);

                // self.bc.load(item_slot);
                // self.emit_const(Constant::Integer(1));
                // self.bc.get_attr();
                self.bc.store(v2_slot);

                if let Some(cond) = condition {
                    self.gen_expr(cond, scope)?;
                    self.emit_jz(&skip_label.clone().unwrap());
                }

                self.bc.load(result_slot);
                self.gen_expr(key, scope)?;
                self.gen_expr(value, scope)?;
                self.bc.set_attr();

                if let Some(ref label) = skip_label {
                    self.emit_label(label);
                }
                self.emit_jmp(&loop_label);
                self.emit_label(&end_label);

                self.bc.load(result_slot);
                scope.pop(self);
            }
            Expr::Range {
                start,
                end,
                inclusive,
            } => {
                self.gen_expr(start, scope)?;
                self.gen_expr(end, scope)?;
                if *inclusive {
                    self.bc.const_true();
                } else {
                    self.bc.const_false();
                }
                self.bc.range();
            }
            Expr::Lambda {
                name,
                params: _,
                body: _,
            } => {
                self.gen_closure(name, scope)?;
            }
            Expr::FieldAccess { object, field } => {
                self.gen_expr(object, scope)?;
                self.emit_const(Constant::String(field.clone()));
                self.bc.get_attr();
            }
            Expr::IndexAccess { object, index } => {
                self.gen_expr(object, scope)?;
                self.gen_expr(index, scope)?;
                self.bc.get_attr();
            }
        }
        Ok(())
    }
}
