use std::collections::{HashMap, HashSet};

use crate::parser::{self, BinOp, Expr, MatchArm, MatchPattern, Stmt, UnOp};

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

/// Where control resumes after a `finally` chain runs because of an early exit.
#[derive(Debug, Clone)]
enum CleanupResume {
    /// Continue at a loop label (`break` / `continue`).
    Jump(String),
    /// Push the value held in this frame slot and return (`return`).
    Return(u32),
}

/// A deferred copy of an enclosing `finally` chain.
///
/// `break` / `continue` / `return` inside a `try` cannot simply `JMP` past the
/// `finally` body, so they jump to a pad that runs the cleanups and then
/// resumes. Pads are emitted after the `finally` body (which always ends in
/// `EXIT_FINALLY`) and therefore outside the protected region: an exception
/// raised while a cleanup runs propagates to the *enclosing* handlers instead of
/// being caught by the `try` being unwound.
#[derive(Debug, Clone)]
struct CleanupPad {
    label: String,
    /// Index in `Scope::pending_finally` of the outermost cleanup to run.
    start: usize,
    resume: CleanupResume,
}

/// An enclosing `try` block that has a `finally` clause.
#[derive(Debug, Clone)]
struct FinallyCtx {
    /// The `finally` body to re-run when control leaves the region early.
    block: Vec<Stmt>,
    pads: Vec<CleanupPad>,
}

/// function scope
#[derive(Debug, Clone, Default)]
pub struct Scope {
    vars: Vec<HashMap<String, VarInfo>>,
    next_slot: usize,
    /// (continue label, break label, length of `pending_finally` at loop entry)
    loop_stack: Vec<(String, String, usize)>,
    /// Enclosing `try`/`finally` regions, innermost last.
    pending_finally: Vec<FinallyCtx>,
    /// Variables captured from enclosing scopes, in order (upvalue slot index = position).
    captures: Vec<String>,
}

impl Scope {
    // fn new() -> Self {
    //     Scope {
    //         vars: vec![HashMap::new()],
    //         next_slot: 0,
    //         loop_stack: Vec::new(),
    //         pending_finally: Vec::new(),
    //         captures: Vec::new(),
    //     }
    // }

    fn with_params(params: &[String]) -> Self {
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
        Scope {
            vars: vec![map],
            next_slot: params.len(),
            loop_stack: Vec::new(),
            pending_finally: Vec::new(),
            captures: Vec::new(),
        }
    }

    fn push(&mut self) {
        self.vars.push(HashMap::new());
    }
    fn pop(&mut self, cg: &mut CodeGen) -> String {
        let s = self.vars.pop().unwrap();
        let label = cg.new_label("__cleanup");
        cg.emit_label(&label);
        s.iter().for_each(|(_, v)| {
            cg.bc.drop_var(v.slot as u32);
        });
        label
    }

    fn declare(&mut self, name: &str, is_const: bool) -> Result<usize, String> {
        if name == "_" { // _ means not caring about it
            return self.declare_temp();
        }
        if self.vars.last().unwrap().contains_key(name) {
            return Err(format!(
                "Variable '{}' already declared in this scope",
                name
            ));
        }
        let slot = self.next_slot;
        self.next_slot += 1;
        self.vars
            .last_mut()
            .unwrap()
            .insert(name.to_string(), VarInfo { slot, is_const });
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

    pub fn cleaup(&mut self) {
        while self.vars.len() > 1 { // keep the outermost/module level vars
            self.vars.pop();
        }
        self.captures = Vec::new();
        self.loop_stack = Vec::new();
        self.pending_finally = Vec::new();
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
    name: &'a String,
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
                        name,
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
                    scopes.last_mut().unwrap().insert(var.clone());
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
                        name,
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
    Constant, ExceptionEntry, ExceptionTable, FUNC_EXPORTED, Function, Module, ModuleBuilder,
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

    fn emit_label(&mut self, name: &str) {
        self.labels.insert(name.to_string(), self.bc.len() as u32);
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

    /// Emit inline copies of the pending `finally` blocks `start..` (innermost
    /// first), so control leaving the region early still runs them.
    fn gen_pending_finally(&mut self, scope: &mut Scope, start: usize) -> Result<(), String> {
        let mut idx = scope.pending_finally.len();
        while idx > start {
            idx -= 1;
            let block = scope.pending_finally[idx].block.clone();
            // This block and everything nested inside it have been consumed;
            // only the enclosing blocks may still run if it exits early.
            let inner = scope.pending_finally.split_off(idx);
            scope.push();
            let result = self.gen_stmts(&block, scope);
            scope.pop(self);
            scope.pending_finally.extend(inner);
            result?;
        }
        Ok(())
    }

    /// Jump to `target`, first running any `finally` blocks that enclose the
    /// jump but are entered after `start` (the loop's cleanup depth).
    fn emit_jump_with_cleanups(
        &mut self,
        scope: &mut Scope,
        start: usize,
        target: &str,
    ) -> Result<(), String> {
        if scope.pending_finally.len() <= start {
            self.emit_jmp(target);
            return Ok(());
        }
        let label = self.new_label("cleanup_");
        self.emit_jmp(&label);
        if let Some(ctx) = scope.pending_finally.last_mut() {
            ctx.pads.push(CleanupPad {
                label,
                start,
                resume: CleanupResume::Jump(target.to_string()),
            });
        }
        Ok(())
    }

    /// Emit the deferred cleanup pads of a `try`/`finally` region.
    fn emit_cleanup_pads(&mut self, scope: &mut Scope, ctx: FinallyCtx) -> Result<(), String> {
        let FinallyCtx { block, pads } = ctx;
        for pad in pads {
            self.emit_label(&pad.label);
            scope.push();
            let result = self.gen_stmts(&block, scope);
            scope.pop(self);
            result?;
            self.gen_pending_finally(scope, pad.start)?;
            match pad.resume {
                CleanupResume::Jump(target) => self.emit_jmp(&target),
                CleanupResume::Return(slot) => {
                    self.bc.load(slot);
                    self.bc.ret();
                }
            }
        }
        Ok(())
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
    }

    pub fn extend_module(
        &mut self,
        stmts: &[Stmt],
        mut scope: Scope,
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
                self.compile_fn_def(full_name, *idx, f.params, f.body, &f.caps)?;
            }
    
            let (idx, f) = self.mb
                .module
                .load_function(MODULE_INIT)
                .ok_or_else(|| format!("function '{}' not found", MODULE_INIT))?;
    
            self.reset_for_function();
            self.gen_stmts(stmts, &mut scope)?;
            self.emit_implicit_return();

            self.resolve_patches()?;

            let exn_table = ExceptionTable {
                entries: std::mem::take(&mut self.exn_entries),
            };
            self.mb.finish_function_with_lines(
                idx,
                std::mem::take(&mut self.bc.code),
                exn_table,
                std::mem::take(&mut self.bc.line_entries),
            );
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
            self.compile_fn_def(full_name, *idx, f.params, f.body, &f.caps)?;
        }

        // Compile the module-level code into `__init__@0`.
        let init_idx = self.mb.add_function(MODULE_INIT, 0);
        let s = self.compile_fn_def(
            "",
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

        let mut fs = Scope::with_params(params);
        fs.captures = a.captures.clone();
        self.gen_stmts(body, &mut fs)?;
        self.emit_implicit_return();

        self.resolve_patches()?;

        let exn_table = ExceptionTable {
            entries: std::mem::take(&mut self.exn_entries),
        };
        self.mb.finish_function_with_lines(
            idx,
            std::mem::take(&mut self.bc.code),
            exn_table,
            std::mem::take(&mut self.bc.line_entries),
        );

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
            // Stmt::Yield { line } => *line,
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
                scope.push();
                self.gen_stmts(then_block, scope)?;
                scope.pop(self);
                self.emit_jmp(&end_label);

                for (cond, block) in else_if_blocks {
                    self.emit_label(&next_label);
                    next_label = self.new_label("if_elif_");
                    self.gen_expr(cond, scope)?;
                    self.emit_jz(&next_label);
                    scope.push();
                    self.gen_stmts(block, scope)?;
                    scope.pop(self);
                    self.emit_jmp(&end_label);
                }
                self.emit_label(&next_label);
                if let Some(block) = else_block {
                    scope.push();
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

                scope.push();
                let loop_cleanup_depth = scope.pending_finally.len();
                scope.loop_stack.push((
                    cont_label.clone(),
                    end_label.clone(),
                    loop_cleanup_depth,
                ));

                if var.is_empty() {
                    // Infinite loop: `for { ... }`
                    self.emit_label(&start_label);
                    self.gen_stmts(body, scope)?;
                    self.emit_label(&cont_label);
                    self.emit_jmp(&start_label);
                    self.emit_label(&end_label);
                } else {
                    let v2 = if let Some(v) = var2 {
                        v
                    } else {
                        "_"
                    };

                    let obj_slot = scope.declare_temp()? as u32;
                    let it_slot = scope.declare_temp()? as u32;
                    let item_slot = scope.declare_temp()? as u32;
                    let v1_slot = scope.declare(var, false)? as u32;
                    let v2_slot = scope.declare(v2, false)? as u32;

                    self.gen_expr(iterable, scope)?;
                    self.bc.dup();
                    self.bc.store(obj_slot);
                    self.bc.iter_new();
                    self.bc.store(it_slot);

                    self.emit_label(&start_label);
                    self.bc.load(it_slot);
                    self.bc.iter_next(); // top of stack is the EOF flag
                    self.emit_jz(&end_label);
                    self.bc.store(item_slot);
                    
                    self.bc.load(item_slot);
                    self.emit_const(Constant::Integer(0));
                    self.bc.get_attr();
                    self.bc.store(v1_slot);

                    self.bc.load(item_slot);
                    self.emit_const(Constant::Integer(1));
                    self.bc.get_attr();
                    self.bc.store(v2_slot);

                    self.gen_stmts(body, scope)?;
                    self.emit_label(&cont_label);
                    self.emit_jmp(&start_label);
                    
                    self.emit_label(&end_label);

                }
                

                scope.loop_stack.pop();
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
                if scope.pending_finally.is_empty() {
                    self.bc.ret();
                } else {
                    // Stash the value, run the `finally` blocks, then return it.
                    let slot = scope.declare_temp()? as u32;
                    self.bc.store(slot);
                    let label = self.new_label("__cleanup_");
                    self.emit_jmp(&label);
                    scope.pending_finally.last_mut().unwrap().pads.push(CleanupPad {
                        label,
                        start: 0,
                        resume: CleanupResume::Return(slot),
                    });
                }
            }
            Stmt::Break { .. } => {
                let (_, label, cleanup_depth) = scope
                    .loop_stack
                    .last()
                    .ok_or_else(|| "'break' outside of loop".to_string())?
                    .clone();
                self.emit_jump_with_cleanups(scope, cleanup_depth, &label)?;
            }
            Stmt::Continue { .. } => {
                let (label, _, cleanup_depth) = scope
                    .loop_stack
                    .last()
                    .ok_or_else(|| "'continue' outside of loop".to_string())?
                    .clone();
                self.emit_jump_with_cleanups(scope, cleanup_depth, &label)?;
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
                let slot = scope.declare(name, true)? as u32;
                self.gen_closure(name, scope)?;
                self.bc.store(slot);
            }
            Stmt::Export {
                name,
                params: _,
                body: _,
                ..
            } => {
                let slot = scope.declare(name, true)? as u32;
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
                    let slot = scope.declare(name, true)? as u32;
                    self.bc.store(slot);
                }
                self.bc.pop(); // pop the ModuleRef
            }
            Stmt::ImportModule { path, alias, .. } => {
                // import "path" as alias → LOAD_MODULE, store ModuleRef as local.
                let module_name_idx = self.mb.add_constant(Constant::String(path.clone())) as u32;
                self.bc.load_module(module_name_idx);
                let slot = scope.declare(&alias, true)? as u32;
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

                let has_catch = catch_block.is_some();
                let has_finally = finally_block.is_some();
                let depth = self.try_depth;
                self.try_depth += 1;

                if has_catch && has_finally {
                    let (var_name, catch_body) = catch_block.as_ref().unwrap();
                    let outer_start = self.bc.len() as u32;
                    let outer_depth = depth;
                    self.try_depth += 1;

                    let inner_start = self.bc.len() as u32;
                    let inner_depth = outer_depth + 1;

                    scope.pending_finally.push(FinallyCtx {
                        block: finally_block.clone().unwrap_or_default(),
                        pads: Vec::new(),
                    });

                    scope.push();
                    self.gen_stmts(try_block, scope)?;
                    scope.pop(self);

                    let inner_end = self.bc.len() as u32;
                    if let Some(ref fl) = finally_label {
                        self.emit_jmp(fl);
                    }

                    if let Some(ref cl) = catch_label {
                        self.emit_label(cl);
                        scope.push();
                        let slot = scope.declare(var_name, false)? as u32;
                        self.bc.store(slot);
                        self.gen_stmts(catch_body, scope)?;
                        scope.pop(self);
                        if let Some(ref fl) = finally_label {
                            self.emit_jmp(fl);
                        }
                    }

                    let ctx = scope.pending_finally.pop();

                    let outer_end = self.bc.len() as u32;

                    // Emit the finally label NOW so the outer entry can reference it.
                    if let Some(ref fl) = finally_label {
                        self.emit_label(fl);
                    }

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
                            .and_then(|l| self.labels.get(l).copied()),
                        depth: outer_depth,
                    });

                    if let Some(finally_body) = finally_block {
                        scope.push();
                        self.gen_stmts(finally_body, scope)?;
                        scope.pop(self);
                        let pos = self.bc.len() + 1;
                        self.patches.push((pos, after_label.clone()));
                        self.bc.exit_finally(0);
                        if let Some(ctx) = ctx {
                            self.emit_cleanup_pads(scope, ctx)?;
                        }
                    }
                    self.emit_label(&after_label);
                    self.try_depth -= 1;
                } else {
                    let start_ip = self.bc.len() as u32;

                    if has_finally {
                        scope.pending_finally.push(FinallyCtx {
                            block: finally_block.clone().unwrap_or_default(),
                            pads: Vec::new(),
                        });
                    }

                    scope.push();
                    self.gen_stmts(try_block, scope)?;
                    scope.pop(self);

                    let end_ip = self.bc.len() as u32;

                    if let Some(ref fl) = finally_label {
                        self.emit_jmp(fl);
                    } else if catch_label.is_some() {
                        self.emit_jmp(&after_label);
                    }

                    if catch_label.is_some() {
                        let cl = catch_label.as_ref().unwrap();
                        let (var_name, catch_body) = catch_block.as_ref().unwrap();
                        self.emit_label(cl);

                        scope.push();
                        let slot = scope.declare(var_name, false)? as u32;
                        self.bc.store(slot);
                        self.gen_stmts(catch_body, scope)?;
                        // release the error at the end of the catch block
                        self.bc.const_null();
                        self.bc.store(slot);
                        scope.pop(self);
                        if let Some(ref fl) = finally_label {
                            self.emit_jmp(fl);
                        }
                    }

                    let ctx = if has_finally {
                        scope.pending_finally.pop()
                    } else {
                        None
                    };

                    if finally_label.is_some() {
                        let fl = finally_label.as_ref().unwrap();
                        let finally_body = finally_block.as_ref().unwrap();
                        self.emit_label(fl);
                        scope.push();
                        self.gen_stmts(finally_body, scope)?;
                        scope.pop(self);
                        let pos = self.bc.len() + 1;
                        self.patches.push((pos, after_label.clone()));
                        self.bc.exit_finally(0);
                        if let Some(ctx) = ctx {
                            self.emit_cleanup_pads(scope, ctx)?;
                        }
                    }
                    self.emit_label(&after_label);

                    self.exn_entries.push(ExceptionEntry {
                        start_ip,
                        end_ip,
                        catch_ip: catch_label
                            .as_ref()
                            .and_then(|l| self.labels.get(l).copied()),
                        finally_ip: if catch_label.is_none() {
                            finally_label
                                .as_ref()
                                .and_then(|l| self.labels.get(l).copied())
                        } else {
                            None
                        },
                        depth,
                    });
                }

                self.try_depth -= 1;
            }
            Stmt::Throw { expr, .. } => {
                self.gen_expr(expr, scope)?;
                self.bc.throw();
            }
            Stmt::Match { value, arms, .. } => {
                self.gen_match(value, arms, scope)?;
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
        scope.push();
        let subject_slot = scope.declare_temp()? as u32;
        self.gen_expr(value, scope)?;
        self.bc.store(subject_slot);

        let end_label = self.new_label("match_end_");

        for arm in arms {
            let next_arm = self.new_label("match_arm_");
            let matched = self.new_label("match_hit_");
            scope.push();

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
                        let slot = scope.declare(name, false)? as u32;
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
                self.emit_const(Constant::Integer(*c as i64));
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
                        self.emit_const(Constant::Bool(false));
                        self.bc.eq();
                    }
                    BinOp::LtEq => {
                        self.gen_expr(right, scope)?;
                        self.gen_expr(left, scope)?;
                        self.bc.lt();
                        self.emit_const(Constant::Bool(false));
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
            Expr::ListComp {
                expr,
                var,
                var2,
                iterable,
                condition,
            } => {
                scope.push();
                self.bc.new_array(0);
                let result_slot = scope.declare_temp()? as u32;
                self.bc.store(result_slot);

                let loop_label = self.new_label("lc_loop_");
                let end_label = self.new_label("lc_end_");
                let skip_label = if condition.is_some() {
                    Some(self.new_label("lc_skip_"))
                } else {
                    None
                };

                let v2 = if let Some(v) = var2 {
                    v
                } else {
                    "_"
                };

                let obj_slot = scope.declare_temp()? as u32;
                let it_slot = scope.declare_temp()? as u32;
                let item_slot = scope.declare_temp()? as u32;
                let v1_slot = scope.declare(var, false)? as u32;
                let v2_slot = scope.declare(v2, false)? as u32;

                // Evaluate the iterable first so a loop variable shadowing an
                // outer name can't leak into the iterable expression.
                self.gen_expr(iterable, scope)?;
                self.bc.dup();
                self.bc.store(obj_slot);
                self.bc.iter_new();
                self.bc.store(it_slot);

                self.emit_label(&loop_label);
                self.bc.load(it_slot);
                self.bc.iter_next(); // returns [[value, ]bool] on the stack
                self.emit_jz(&end_label);

                self.bc.store(item_slot);
                self.bc.load(item_slot);
                self.emit_const(Constant::Integer(0));
                self.bc.get_attr();
                self.bc.store(v1_slot);

                self.bc.load(item_slot);
                self.emit_const(Constant::Integer(1));
                self.bc.get_attr();
                self.bc.store(v2_slot);

                if let Some(cond) = condition {
                    self.gen_expr(cond, scope)?;
                    self.emit_jz(&skip_label.clone().unwrap());
                }

                self.bc.load(result_slot);
                self.gen_expr(expr, scope)?;
                self.bc.array_push();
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
                scope.push();
                // Create empty object
                self.bc.new_obj();
                let result_slot = scope.declare_temp()? as u32;
                self.bc.store(result_slot);

                let loop_label = self.new_label("oc_loop_");
                let end_label = self.new_label("oc_end_");
                let skip_label = if condition.is_some() {
                    Some(self.new_label("oc_skip_"))
                } else {
                    None
                };


                let v2 = if let Some(v) = var2 {
                    v
                } else {
                    "_"
                };

                let obj_slot = scope.declare_temp()? as u32;
                let it_slot = scope.declare_temp()? as u32;
                let item_slot = scope.declare_temp()? as u32;
                let v1_slot = scope.declare(var, false)? as u32;
                let v2_slot = scope.declare(v2, false)? as u32;

                // Evaluate the iterable first so a loop variable shadowing an
                // outer name can't leak into the iterable expression.
                self.gen_expr(iterable, scope)?;
                self.bc.dup();
                self.bc.store(obj_slot);
                self.bc.iter_new();
                self.bc.store(it_slot);

                self.emit_label(&loop_label);
                self.bc.load(it_slot);
                self.bc.iter_next(); // returns [[value, ]bool] on the stack
                self.emit_jz(&end_label);

                self.bc.store(item_slot);
                self.bc.load(item_slot);
                self.emit_const(Constant::Integer(0));
                self.bc.get_attr();
                self.bc.store(v1_slot);

                self.bc.load(item_slot);
                self.emit_const(Constant::Integer(1));
                self.bc.get_attr();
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
