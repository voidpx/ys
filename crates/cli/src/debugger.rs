//! Interactive, source-level command-line debugger.
//!
//! The debugger is installed on [`crate::vm::YsVMConfig::debugger`] and receives
//! a [`DebugContext`] before every YS instruction. It blocks the executing
//! routine while it owns the prompt, which makes breakpoints and stepping
//! stop-the-world from the point of view of the routine being debugged.
//!
//! Breakpoints are line based and resolved through each function's
//! `line_table`; stepping is line based as well, with an instruction-level view
//! available through `disasm`.

use std::{
    collections::HashMap,
    io::{self, BufRead, IsTerminal, Write},
    path::PathBuf,
    sync::Mutex,
};

use ys_core::{
    disassembler,
    module::{Function, LocalName},
    rt::{CallFrame, Frame, VT_CHAR, VT_STR, VT_STRING, Value, YsCallFrame},
    vm::{DebugContext, Debugger},
};

// ============================================================================
// Public entry point
// ============================================================================

/// A blocking, stdin-driven debugger.
#[derive(Debug)]
pub struct CliDebugger {
    inner: Mutex<State>,
}

impl CliDebugger {
    /// `entry_path` is the file passed on the command line; it is used as a
    /// fallback when locating source files for modules. `initial_breaks` seeds
    /// line breakpoints before execution starts (for `--break`).
    pub fn new(
        stop_on_entry: bool,
        entry_path: Option<String>,
        initial_breaks: &[u32],
    ) -> Self {
        let mut next_bp_id = 1;
        let breakpoints = initial_breaks
            .iter()
            .map(|&line| {
                let id = next_bp_id;
                next_bp_id += 1;
                Breakpoint {
                    id,
                    kind: BpKind::Line(line),
                    module: None,
                }
            })
            .collect();
        Self {
            inner: Mutex::new(State {
                mode: Mode::Continue,
                last_resume: Mode::StepInto,
                last_was_resume: true,
                anchor: None,
                breakpoints,
                next_bp_id,
                stop_on_entry,
                started: false,
                selected_frame: 0,
                source_cache: HashMap::new(),
                entry_path,
            }),
        }
    }
}

impl Debugger for CliDebugger {
    fn before_instruction(&self, ctx: DebugContext<'_>) {
        let mut st = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut ctx = ctx;

        // Fast path: nothing can stop here.
        if st.started && st.mode == Mode::Continue && st.breakpoints.is_empty() {
            return;
        }

        let Some((depth, site, line)) = current_site(&ctx) else {
            return;
        };

        let first_instruction = !st.started;
        st.started = true;

        let bp = st.breakpoint_at(
            &site.module,
            current_func(&ctx).unwrap().func,
            site.ip,
        );
        let reason = if first_instruction && st.stop_on_entry {
            Some(StopReason::Entry)
        } else if let Some(id) = bp {
            Some(StopReason::Breakpoint(id))
        } else if st.step_should_stop(ctx.yr.id, &site, depth, line) {
            Some(if st.mode == Mode::StepInstruction {
                StopReason::Instruction
            } else {
                StopReason::Step
            })
        } else {
            None
        };

        let Some(reason) = reason else {
            return;
        };

        st.selected_frame = 0;
        st.anchor = None;

        Self::render_stop(&mut st, &ctx, &reason);
        loop {
            let input = read_line();
            match Self::dispatch(&mut st, &mut ctx, &input) {
                Outcome::Stay => {}
                Outcome::Quit => std::process::exit(0),
                Outcome::Resume(mode) => {
                    st.begin_resume(&ctx, mode);
                    return;
                }
            }
        }
    }
}

// ============================================================================
// State
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Continue,
    StepInto,
    StepInstruction,
    StepOver,
    StepOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Stay,
    Quit,
    Resume(Mode),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Site {
    module: String,
    func: usize,
    ip: usize,
}

#[derive(Debug, Clone)]
struct Anchor {
    yr: u64,
    depth: usize,
    line: Option<u32>,
    site: Site,
}

/// What a breakpoint matches.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BpKind {
    /// A source line, optionally at statement granularity.
    Line(u32),
    /// The first instruction of a named function.
    FuncEntry(String),
    /// An instruction offset, optionally within a named function.
    Addr { func: Option<String>, ip: u32 },
}

#[derive(Debug, Clone)]
struct Breakpoint {
    id: u32,
    kind: BpKind,
    /// Optional module/file filter (substring match on the module name).
    module: Option<String>,
}

#[derive(Debug, Clone)]
enum StopReason {
    Entry,
    Breakpoint(u32),
    Step,
    Instruction,
}

#[derive(Debug)]
struct State {
    mode: Mode,
    last_resume: Mode,
    /// True when the previous command resumed execution; Enter repeats only such commands.
    last_was_resume: bool,
    anchor: Option<Anchor>,
    breakpoints: Vec<Breakpoint>,
    next_bp_id: u32,
    stop_on_entry: bool,
    started: bool,
    selected_frame: usize,
    source_cache: HashMap<String, Option<Vec<String>>>,
    entry_path: Option<String>,
}

impl State {
    fn breakpoint_at(&self, module: &str, func: &Function, ip: usize) -> Option<u32> {
        self.breakpoints.iter().find_map(|bp| {
            if let Some(filter) = &bp.module
                && !module.contains(filter)
            {
                return None;
            }
            let hit = match &bp.kind {
                BpKind::Line(line) => func
                    .line_table
                    .iter()
                    .any(|e| e.offset == ip as u32 && e.line == *line),
                BpKind::FuncEntry(name) => ip == 0 && func_matches(name, &func.name),
                BpKind::Addr { func: name, ip: addr } => {
                    *addr as usize == ip
                        && name
                            .as_ref()
                            .is_none_or(|n| func_matches(n, &func.name))
                }
            };
            hit.then_some(bp.id)
        })
    }

    fn step_should_stop(
        &self,
        yr: u64,
        site: &Site,
        depth: usize,
        line: Option<u32>,
    ) -> bool {
        if self.mode == Mode::Continue {
            return false;
        }
        let Some(anchor) = &self.anchor else {
            return true;
        };
        if anchor.yr != yr {
            return false;
        }
        let changed_line = match (anchor.line, line) {
            (Some(a), Some(b)) => a != b,
            _ => site != &anchor.site,
        };
        match self.mode {
            Mode::Continue => false,
            // Instruction stepping stops at the very next instruction of this
            // routine; the anchor only scopes it to the resuming routine.
            Mode::StepInstruction => true,
            Mode::StepInto => depth != anchor.depth || changed_line,
            Mode::StepOver => {
                if depth < anchor.depth {
                    true
                } else {
                    depth == anchor.depth && changed_line
                }
            }
            Mode::StepOut => depth < anchor.depth,
        }
    }

    fn begin_resume(&mut self, ctx: &DebugContext<'_>, mode: Mode) {
        self.mode = mode;
        self.last_resume = mode;
        self.last_was_resume = true;
        if mode == Mode::Continue {
            self.anchor = None;
            return;
        }
        if let Some((depth, site, line)) = current_site(ctx) {
            self.anchor = Some(Anchor {
                yr: ctx.yr.id,
                depth,
                line,
                site,
            });
        }
    }

    fn selected(&self, ctx: &DebugContext<'_>) -> Option<usize> {
        ctx.call_stack
            .frames
            .len()
            .checked_sub(self.selected_frame + 1)
    }
}

// ============================================================================
// Frame helpers
// ============================================================================

fn current_func<'a>(ctx: &'a DebugContext<'_>) -> Option<&'a YsCallFrame> {
    match &ctx.call_stack.frames.last()?.frame {
        Frame::YsCallFrame(f) => Some(f),
        _ => None,
    }
}

fn current_site(ctx: &DebugContext<'_>) -> Option<(usize, Site, Option<u32>)> {
    let f = current_func(ctx)?;
    let site = Site {
        module: f.module.name.clone(),
        func: f.func_index,
        ip: f.ip,
    };
    Some((ctx.call_stack.frames.len(), site, f.func.line_at(f.ip)))
}

fn ys_frame(cf: &CallFrame) -> Option<&YsCallFrame> {
    match &cf.frame {
        Frame::YsCallFrame(f) => Some(f),
        _ => None,
    }
}

fn live_locals(f: &YsCallFrame) -> Vec<&LocalName> {
    f.func.locals_at(f.ip)
}

/// Locals that are visible by name at the current ip: when a name is shadowed,
/// the innermost (most recently declared) binding wins.
fn visible_locals(f: &YsCallFrame) -> Vec<&LocalName> {
    let mut locals = live_locals(f);
    locals.sort_by_key(|l| std::cmp::Reverse(l.start_ip));
    let mut seen = std::collections::HashSet::new();
    locals.retain(|l| seen.insert(l.name.clone()));
    locals.sort_by_key(|l| l.slot);
    locals
}

fn local_value_of(cf: &CallFrame, slot: u32) -> Option<Value> {
    cf.local_variables.get(slot as usize).map(|(v, _)| *v)
}

fn local_value(cf: &CallFrame, slot: u32) -> String {
    local_value_of(cf, slot)
        .map(value_str)
        .unwrap_or_else(|| "<out of range>".to_string())
}

/// gdb-style numeric view of a scalar value.
fn numeric_view(v: Value) -> Option<(u64, i64, f64)> {
    if v.is_int() {
        let i = v.get_int().ok()?;
        return Some((i as u64, i, i as f64));
    }
    if v.is_float() {
        let f = v.get_float().ok()?;
        return Some((f.to_bits(), f as i64, f));
    }
    if v.is_bool() {
        let b = v.get_bool().ok()? as u64;
        return Some((b, b as i64, b as f64));
    }
    if v.get_type() == VT_CHAR {
        let c = v.obj as u32 as u64;
        return Some((c, c as i64, c as f64));
    }
    None
}

/// Render `v` using a gdb-ish format letter. Formats that do not apply fall
/// back to the value's normal display form.
fn format_value(v: Value, fmt: PrintFormat) -> String {
    match fmt {
        PrintFormat::Hex => numeric_view(v)
            .map(|(u, _, _)| format!("0x{u:x}"))
            .unwrap_or_else(|| value_str(v)),
        PrintFormat::Decimal => numeric_view(v)
            .map(|(_, i, _)| i.to_string())
            .unwrap_or_else(|| value_str(v)),
        PrintFormat::Unsigned => numeric_view(v)
            .map(|(u, _, _)| u.to_string())
            .unwrap_or_else(|| value_str(v)),
        PrintFormat::Octal => numeric_view(v)
            .map(|(u, _, _)| format!("0o{u:o}"))
            .unwrap_or_else(|| value_str(v)),
        PrintFormat::Binary => numeric_view(v)
            .map(|(u, _, _)| format!("0b{u:b}"))
            .unwrap_or_else(|| value_str(v)),
        PrintFormat::Float => numeric_view(v)
            .map(|(_, _, f)| format!("{f}"))
            .unwrap_or_else(|| value_str(v)),
        PrintFormat::Char => {
            if let Some((u, _, _)) = numeric_view(v) {
                match u32::try_from(u).ok().and_then(char::from_u32) {
                    Some(c) => format!("'{}'", c.escape_default()),
                    None => format!("<invalid char {u}>"),
                }
            } else if v.get_type() == VT_STR || v.get_type() == VT_STRING {
                v.get_str().ok().and_then(|s| s.chars().next()).map_or_else(
                    || value_str(v),
                    |c| format!("'{}'", c.escape_default()),
                )
            } else if v.get_type() == VT_CHAR {
                char::from_u32(v.obj as u32).map_or_else(
                    || value_str(v),
                    |c| format!("'{}'", c.escape_default()),
                )
            } else {
                value_str(v)
            }
        }
        PrintFormat::String => {
            if v.get_type() == VT_STR || v.get_type() == VT_STRING {
                v.get_str().map(str::to_string).unwrap_or_else(|_| value_str(v))
            } else if v.get_type() == VT_CHAR {
                char::from_u32(v.obj as u32)
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| value_str(v))
            } else {
                value_str(v)
            }
        }
        PrintFormat::Address => format!("0x{:x}", v.obj),
    }
}

/// Parse the optional `/f` prefix of `print` (e.g. `p /x n`).
fn parse_print_spec(rest: &str) -> Result<(Option<PrintFormat>, &str), String> {
    let rest = rest.trim();
    if let Some(after) = rest.strip_prefix('/') {
        let (f, name) = match after.split_once(char::is_whitespace) {
            Some((f, name)) => (f, name.trim()),
            None => (after, ""),
        };
        let fmt = PrintFormat::parse(f)
            .ok_or_else(|| format!("Unknown print format '/{f}'. Formats: x d u o t c f s a."))?;
        Ok((Some(fmt), name))
    } else {
        Ok((None, rest))
    }
}

fn value_str(v: Value) -> String {
    v.format().unwrap_or_else(|_| format!("{:?}", v))
}

fn func_label(f: &YsCallFrame) -> String {
    format!("{}:{}()", f.module.name, f.function_name)
}

// ============================================================================
// Rendering
// ============================================================================

impl CliDebugger {
    fn render_stop(st: &mut State, ctx: &DebugContext<'_>, reason: &StopReason) {
        let Some(f) = current_func(ctx) else {
            return;
        };
        let line = f.func.line_at(f.ip);
        println!();
        match reason {
            StopReason::Entry => println!("Stopped on entry."),
            StopReason::Breakpoint(id) => println!(
                "Breakpoint {id} hit at {} line {}.",
                f.module.name,
                line.unwrap_or(0)
            ),
            StopReason::Step => {
                println!("Stepped to {} line {}.", f.module.name, line.unwrap_or(0))
            }
            StopReason::Instruction => {
                println!(
                    "Stepped instruction at {} ip 0x{:04x} (line {}).",
                    f.module.name,
                    f.ip,
                    line.unwrap_or(0)
                )
            }
        }
        println!(
            "#0  {} at {}:{}  (ip 0x{:04x})",
            func_label(f),
            f.module.name,
            line.map(|l| l.to_string()).unwrap_or_else(|| "?".into()),
            f.ip
        );
        if let Some(line) = line {
            print_source_window(st, &f.module.name, line as usize, 2);
        }
    }

    fn print_help() {
        println!(
            "\
Commands:
  c, continue              resume execution
  s, step                  step into the next source line / callee
  si, stepi                step one VM instruction
  n, next                  step over the next source line
  o, out                   run until the current function returns
  b, break <spec>          breakpoint: <line> | <file:line> | <func> |
                           <func:0xADDR> | <func+0xADDR> | 0xADDR
  d, delete [id]           delete breakpoint <id>, or all when omitted
  bl, breakpoints          list breakpoints
  bt, backtrace            print the call stack (0 = innermost)
  st, stack                examine the operand stack
  f, frame [n]             select frame n (0 = innermost); no n shows the stack
  l, list [n]              show n lines of source around the selected frame
  i, info <what>           what = locals | args | upvalues | stack | frame
  p, print[/f] [name]      print a local/upvalue; f = x d u o t c f s a
  set <name> = <value>     assign a literal to a local or upvalue
  dis, disasm [n]          disassemble n instructions around the current ip
  q, quit                  exit the debugger
  <enter>                  repeat the previous resume command (if any)"
        );
    }

    /// Print the stack once, marking the selected frame with `>`.
    fn render_backtrace_marked(ctx: &DebugContext<'_>, selected: usize) {
        let frames = &ctx.call_stack.frames;
        let n = frames.len();
        for (i, cf) in frames.iter().enumerate().rev() {
            let idx = n - 1 - i;
            let marker = if idx == selected { ">" } else { " " };
            match &cf.frame {
                Frame::YsCallFrame(f) => {
                    let line = f.func.line_at(f.ip);
                    println!(
                        "{marker}#{idx}  {} at {}:{}  (ip 0x{:04x})",
                        func_label(f),
                        f.module.name,
                        line.map(|l| l.to_string()).unwrap_or_else(|| "?".into()),
                        f.ip
                    );
                }
                Frame::NativeMethodFrame(f) => {
                    println!("{marker}#{idx}  [native] {}", f.func_name);
                }
            }
        }
    }

    fn render_stack(ctx: &DebugContext<'_>) {
        if ctx.stack.is_empty() {
            println!("(operand stack is empty)");
            return;
        }
        println!("operand stack ({} values, top first):", ctx.stack.len());
        for (i, v) in ctx.stack.data.iter().rev().enumerate().take(32) {
            println!("  [{i}] {}", value_str(*v));
        }
    }

    /// `frame`/`f [n]`: with no argument, show the current frame plus the
    /// stack; with a number, select that frame (0 = innermost, as in `bt`).
    fn command_frame(st: &mut State, ctx: &DebugContext<'_>, rest: &str) {
        if rest.trim().is_empty() {
            // Show the stack exactly once; the selected frame is marked with
            // `>`. Printing `render_frame` first would repeat that frame.
            Self::render_backtrace_marked(ctx, st.selected_frame);
            return;
        }
        let total = ctx.call_stack.frames.len();
        match parse_frame_index(rest) {
            Some(n) if n < total => {
                st.selected_frame = n;
                Self::render_frame(st, ctx);
            }
            Some(_) => println!(
                "No frame {}; valid frames are 0..={}.",
                rest.trim(),
                total.saturating_sub(1)
            ),
            None => println!(
                "Invalid frame '{}'; valid frames are 0..={}.",
                rest.trim(),
                total.saturating_sub(1)
            ),
        }
    }

    fn render_frame(st: &State, ctx: &DebugContext<'_>) {
        let total = ctx.call_stack.frames.len();
        let Some(vi) = st.selected(ctx) else {
            println!("No frame selected.");
            return;
        };
        let cf = &ctx.call_stack.frames[vi];
        let range = format!("0..={}", total.saturating_sub(1));
        match &cf.frame {
            Frame::YsCallFrame(f) => {
                let line = f.func.line_at(f.ip);
                println!(
                    "#{}  {} at {}:{}  (ip 0x{:04x})   [frame {} of {}]",
                    st.selected_frame,
                    func_label(f),
                    f.module.name,
                    line.map(|l| l.to_string()).unwrap_or_else(|| "?".into()),
                    f.ip,
                    st.selected_frame,
                    range,
                );
            }
            Frame::NativeMethodFrame(f) => println!(
                "#{}  [native] {}   [frame {} of {}]",
                st.selected_frame, f.func_name, st.selected_frame, range
            ),
        }
    }

    fn render_locals(st: &State, ctx: &DebugContext<'_>, kind: LocalsKind) {
        let Some(vi) = st.selected(ctx) else {
            println!("No frame selected.");
            return;
        };
        let cf = &ctx.call_stack.frames[vi];
        let Some(f) = ys_frame(cf) else {
            println!("Frame has no YS locals.");
            return;
        };
        match kind {
            LocalsKind::Args => {
                let args: Vec<_> = live_locals(f)
                    .into_iter()
                    .filter(|l| l.slot < f.func.num_args)
                    .collect();
                if args.is_empty() {
                    println!("(no arguments)");
                }
                for l in args {
                    println!("  {} = {}", l.name, local_value(cf, l.slot));
                }
            }
            LocalsKind::Locals => {
                let locals = visible_locals(f);
                if locals.is_empty() {
                    println!("(no locals in scope)");
                }
                for l in locals {
                    println!("  {} = {}", l.name, local_value(cf, l.slot));
                }
            }
            LocalsKind::Upvalues => {
                if f.func.debug_info.upvalues.is_empty() {
                    println!("(no upvalues)");
                }
                for (idx, name) in f.func.debug_info.upvalues.iter().enumerate() {
                    let v = f
                        .upvalues
                        .get(idx)
                        .map(|v| value_str(*v))
                        .unwrap_or_else(|| "<closed>".into());
                    println!("  {name} = {v}");
                }
            }
        }
    }

    fn render_print(
        st: &State,
        ctx: &DebugContext<'_>,
        name: &str,
        fmt: Option<PrintFormat>,
    ) {
        let render = |v: Value| match fmt {
            Some(f) => format_value(v, f),
            None => value_str(v),
        };
        let Some(vi) = st.selected(ctx) else {
            println!("No frame selected.");
            return;
        };
        let cf = &ctx.call_stack.frames[vi];
        let Some(f) = ys_frame(cf) else {
            println!("Frame has no YS locals.");
            return;
        };
        if name.is_empty() {
            if fmt.is_none() {
                Self::render_locals(st, ctx, LocalsKind::Locals);
                Self::render_locals(st, ctx, LocalsKind::Upvalues);
                return;
            }
            for l in visible_locals(f) {
                if let Some(v) = local_value_of(cf, l.slot) {
                    println!("  {} = {}", l.name, render(v));
                }
            }
            for (idx, upname) in f.func.debug_info.upvalues.iter().enumerate() {
                if let Some(v) = f.upvalues.get(idx) {
                    println!("  {upname} = {}", render(*v));
                }
            }
            return;
        }
        match resolve_name(f, name) {
            Some(ValueRef::Local(slot)) => match local_value_of(cf, slot) {
                Some(v) => println!("{name} = {}", render(v)),
                None => println!("Slot {slot} is out of range."),
            },
            Some(ValueRef::Upvalue(idx)) => match f.upvalues.get(idx) {
                Some(v) => println!("{name} = {}", render(*v)),
                None => println!("Upvalue {idx} is closed."),
            },
            None => println!("No variable named '{name}' in scope."),
        }
    }

    fn render_set(st: &mut State, ctx: &mut DebugContext<'_>, rest: &str) {
        let Some((name, raw)) = rest.split_once('=') else {
            println!("usage: set <name> = <literal>");
            return;
        };
        let name = name.trim();
        let Some(value) = parse_literal(raw.trim()) else {
            println!("Cannot parse literal '{}'.", raw.trim());
            return;
        };
        let Some(vi) = st.selected(ctx) else {
            println!("No frame selected.");
            return;
        };
        let cf = &mut ctx.call_stack.frames[vi];
        let resolved = match &cf.frame {
            Frame::YsCallFrame(f) => resolve_name(f, name),
            Frame::NativeMethodFrame(_) => None,
        };
        match resolved {
            Some(ValueRef::Local(slot)) => {
                if let Some(slot) = cf.local_variables.get_mut(slot as usize) {
                    let old = std::mem::replace(&mut slot.0, value);
                    old.put();
                    println!("{name} = {}", value_str(value));
                } else {
                    println!("Slot {slot} is out of range.");
                }
            }
            Some(ValueRef::Upvalue(idx)) => {
                let Frame::YsCallFrame(f) = &mut cf.frame else {
                    println!("Frame has no upvalues.");
                    return;
                };
                if let Some(slot) = f.upvalues.get_mut(idx) {
                    let old = std::mem::replace(slot, value);
                    old.put();
                    println!("{name} = {}", value_str(value));
                } else {
                    println!("Upvalue {idx} is out of range.");
                }
            }
            None => println!("No variable named '{name}' in scope."),
        }
    }

    fn add_breakpoint(st: &mut State, ctx: &DebugContext<'_>, rest: &str) {
        let spec = match parse_break_spec(rest) {
            Ok(spec) => spec,
            Err(msg) => {
                println!("{msg}");
                return;
            }
        };
        let (kind, module) = match spec {
            BreakSpec::Line { line, module } => (BpKind::Line(line), module),
            BreakSpec::Func { name } => (BpKind::FuncEntry(name), None),
            BreakSpec::Addr { func, ip } => {
                // With no function given, scope the address to the frame the
                // debugger is currently stopped in.
                let func = func.or_else(|| current_func(ctx).map(|f| f.function_name.clone()));
                (BpKind::Addr { func, ip }, None)
            }
        };
        let warning = validate_breakpoint(ctx, &kind, module.as_deref());
        let id = st.next_bp_id;
        st.next_bp_id += 1;
        println!("Breakpoint {id} {}.", describe_bp(&kind, module.as_deref()));
        st.breakpoints.push(Breakpoint { id, kind, module });
        if let Some(w) = warning {
            println!("warning: {w}; breakpoint may never hit.");
        }
    }

    fn delete_breakpoint(st: &mut State, rest: &str) {
        if rest.trim().is_empty() {
            st.breakpoints.clear();
            println!("Deleted all breakpoints.");
            return;
        }
        match rest.trim().parse::<u32>() {
            Ok(id) => {
                let before = st.breakpoints.len();
                st.breakpoints.retain(|b| b.id != id);
                if st.breakpoints.len() == before {
                    println!("No breakpoint {id}.");
                } else {
                    println!("Deleted breakpoint {id}.");
                }
            }
            Err(_) => println!("usage: delete [id]"),
        }
    }

    fn list_breakpoints(st: &State) {
        if st.breakpoints.is_empty() {
            println!("(no breakpoints)");
            return;
        }
        for b in &st.breakpoints {
            println!("  {}  {}", b.id, describe_bp(&b.kind, b.module.as_deref()));
        }
    }

    fn render_list(st: &mut State, ctx: &DebugContext<'_>, rest: &str) {
        let radius = rest.trim().parse::<usize>().unwrap_or(4).clamp(1, 100);
        let Some(vi) = st.selected(ctx) else {
            println!("No frame selected.");
            return;
        };
        let Some(f) = ys_frame(&ctx.call_stack.frames[vi]) else {
            println!("Frame has no source.");
            return;
        };
        let Some(line) = f.func.line_at(f.ip) else {
            println!("No line information for this frame.");
            return;
        };
        print_source_window(st, &f.module.name, line as usize, radius);
    }

    fn render_disasm(st: &mut State, ctx: &DebugContext<'_>, rest: &str) {
        let radius = rest.trim().parse::<usize>().unwrap_or(6).clamp(1, 200);
        let Some(vi) = st.selected(ctx) else {
            println!("No frame selected.");
            return;
        };
        let Some(f) = ys_frame(&ctx.call_stack.frames[vi]) else {
            println!("Frame has no bytecode.");
            return;
        };
        let insns = disassembler::decode_instructions(f.module, f.func);
        let Some(cur) = insns.iter().position(|i| i.offset == f.ip) else {
            println!("Cannot locate ip 0x{:04x} in the instruction stream.", f.ip);
            return;
        };
        let width = insns
            .iter()
            .map(|i| (i.raw.len().saturating_sub(1)) * 3 + 2)
            .max()
            .unwrap_or(2);
        let start = cur.saturating_sub(radius);
        let end = (cur + radius + 1).min(insns.len());
        println!("; {} ({} bytes)", func_label(f), f.func.instructions.len());
        for (i, insn) in insns.iter().enumerate().take(end).skip(start) {
            let marker = if i == cur { "=>" } else { "  " };
            println!("{marker} {}", insn.line(width));
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum LocalsKind {
    Locals,
    Args,
    Upvalues,
}

/// Match a user-supplied function name against a compiled function's name.
/// Accepts the exact name or the short name of a nested (`a$b`) function.
fn func_matches(name: &str, actual: &str) -> bool {
    name == actual || actual.rsplit('$').next() == Some(name)
}

/// Parse a `0x`-prefixed instruction address.
fn parse_addr(s: &str) -> Option<u32> {
    let s = s.trim();
    let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    u32::from_str_radix(&hex.replace('_', ""), 16).ok()
}

/// A parsed `break` argument.
enum BreakSpec {
    Line { line: u32, module: Option<String> },
    Func { name: String },
    Addr { func: Option<String>, ip: u32 },
}

/// Parse the many accepted `break` forms:
///
/// * `42`                     - line 42 in any module
/// * `prog.ys:42`             - line 42 in the module matching `prog.ys`
/// * `42 prog.ys`             - legacy `break <line> <file>` form
/// * `fibonacci`              - entry of function `fibonacci`
/// * `0x2a`, `*0x2a`          - instruction offset in the current function
/// * `fibonacci:0x2a`, `fibonacci+0x2a` - offset within a named function
fn parse_break_spec(rest: &str) -> Result<BreakSpec, String> {
    let t = rest.trim();
    let usage = "usage: break <line | file:line | func | func:0xADDR | 0xADDR>";
    if t.is_empty() {
        return Err(usage.to_string());
    }

    // Legacy two-token form: `<line> <file>`.
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() == 2
        && let Ok(line) = words[0].parse::<u32>()
    {
        return Ok(BreakSpec::Line {
            line,
            module: Some(words[1].to_string()),
        });
    }

    // `*0xADDR` — absolute instruction offset (gdb style).
    if let Some(addr) = t.strip_prefix('*') {
        return parse_addr(addr)
            .map(|ip| BreakSpec::Addr { func: None, ip })
            .ok_or_else(|| format!("invalid address '{addr}'"));
    }

    // `file:line` or `func:0xADDR`.
    if let Some((left, right)) = t.rsplit_once(':') {
        let (left, right) = (left.trim(), right.trim());
        if left.is_empty() || right.is_empty() {
            return Err(usage.to_string());
        }
        if let Some(ip) = parse_addr(right) {
            return Ok(BreakSpec::Addr {
                func: Some(left.to_string()),
                ip,
            });
        }
        if let Ok(line) = right.parse::<u32>() {
            return Ok(BreakSpec::Line {
                line,
                module: Some(left.to_string()),
            });
        }
        return Err(format!("invalid breakpoint '{t}'"));
    }

    // `func+0xADDR`.
    if let Some((left, right)) = t.rsplit_once('+')
        && let Some(ip) = parse_addr(right)
    {
        return Ok(BreakSpec::Addr {
            func: Some(left.trim().to_string()),
            ip,
        });
    }

    // Bare `0xADDR`.
    if let Some(ip) = parse_addr(t) {
        return Ok(BreakSpec::Addr { func: None, ip });
    }

    // Bare line number.
    if let Ok(line) = t.parse::<u32>() {
        return Ok(BreakSpec::Line { line, module: None });
    }

    // Otherwise treat it as a function name.
    if t.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '/' | '-' | '@'))
    {
        return Ok(BreakSpec::Func {
            name: t.to_string(),
        });
    }
    Err(format!("invalid breakpoint '{t}'"))
}

/// Human-readable description used when adding and listing breakpoints.
fn describe_bp(kind: &BpKind, module: Option<&str>) -> String {
    let base = match kind {
        BpKind::Line(line) => format!("at line {line}"),
        BpKind::FuncEntry(name) => format!("at function {name}() entry"),
        BpKind::Addr { func: Some(name), ip } => format!("at {name}+0x{ip:x}"),
        BpKind::Addr { func: None, ip } => format!("at ip 0x{ip:x}"),
    };
    match module {
        Some(m) => format!("{base} in {m}"),
        None => base,
    }
}

/// Warn when a breakpoint cannot match any loaded instruction.
fn validate_breakpoint(ctx: &DebugContext<'_>, kind: &BpKind, module: Option<&str>) -> Option<String> {
    let list = ctx.vm.modules.read().unwrap();
    let funcs = || {
        list.modules
            .iter()
            .filter(|lm| module.is_none_or(|m| lm.module.name.contains(m)))
            .flat_map(|lm| lm.module.functions.iter())
    };
    match kind {
        BpKind::Line(line) => {
            let found = funcs().any(|f| f.line_table.iter().any(|e| e.line == *line));
            (!found).then(|| format!("no instruction mapped to line {line}"))
        }
        BpKind::FuncEntry(name) => {
            let found = funcs().any(|f| func_matches(name, &f.name));
            (!found).then(|| format!("no function named '{name}'"))
        }
        BpKind::Addr { func, ip } => {
            let found = funcs().any(|f| {
                func.as_ref().is_none_or(|n| func_matches(n, &f.name))
                    && (*ip as usize) < f.instructions.len()
            });
            (!found).then(|| match func {
                Some(name) => format!("no instruction at {name}+0x{ip:x}"),
                None => format!("no instruction at ip 0x{ip:x}"),
            })
        }
    }
}

/// Parse a frame index from user input, accepting `2`, `#2`, or ` 2 extra`.
fn parse_frame_index(s: &str) -> Option<usize> {
    let token = s.split_whitespace().next()?;
    token.strip_prefix('#').unwrap_or(token).parse::<usize>().ok()
}

#[derive(Debug, Clone, Copy)]
enum ValueRef {
    Local(u32),
    Upvalue(usize),
}

/// gdb-style print formats supported by `p[/f]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrintFormat {
    Hex,
    Decimal,
    Unsigned,
    Octal,
    Binary,
    Char,
    Float,
    String,
    Address,
}

impl PrintFormat {
    fn parse(s: &str) -> Option<Self> {
        let mut chars = s.chars();
        let c = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        Some(match c {
            'x' => Self::Hex,
            'd' => Self::Decimal,
            'u' => Self::Unsigned,
            'o' => Self::Octal,
            't' => Self::Binary,
            'c' => Self::Char,
            'f' => Self::Float,
            's' => Self::String,
            'a' => Self::Address,
            _ => return None,
        })
    }
}

fn resolve_name(f: &YsCallFrame, name: &str) -> Option<ValueRef> {
    if let Some(slot) = name.strip_prefix('$').and_then(|s| s.parse::<u32>().ok()) {
        return Some(ValueRef::Local(slot));
    }
    if let Some(l) = live_locals(f)
        .into_iter()
        .filter(|l| l.name == name)
        .max_by_key(|l| l.start_ip)
    {
        return Some(ValueRef::Local(l.slot));
    }
    if let Some(idx) = f
        .func
        .debug_info
        .upvalues
        .iter()
        .position(|n| n == name)
    {
        return Some(ValueRef::Upvalue(idx));
    }
    None
}

fn parse_literal(s: &str) -> Option<Value> {
    let s = s.trim();
    if s == "null" {
        return Some(Value::null());
    }
    if s == "true" {
        return Some(Value::bool(true));
    }
    if s == "false" {
        return Some(Value::bool(false));
    }
    if let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return Some(Value::string(inner.to_string()));
    }
    if let Some(inner) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
        && inner.chars().count() == 1
    {
        return Some(Value::char(inner.chars().next().unwrap()));
    }
    if let Ok(i) = s.parse::<i64>() {
        return Some(Value::int(i));
    }
    if let Ok(f) = s.parse::<f64>() {
        return Some(Value::float(f));
    }
    None
}

// ============================================================================
// Source display
// ============================================================================

fn print_source_window(st: &mut State, module: &str, line: usize, radius: usize) {
    let Some(lines) = st.source_lines(module) else {
        println!("(source for '{module}' is not available)");
        return;
    };
    if lines.is_empty() {
        return;
    }
    let line = line.max(1).min(lines.len());
    let start = line.saturating_sub(radius).max(1);
    let end = (line + radius).min(lines.len());
    for n in start..=end {
        let marker = if n == line { ">" } else { " " };
        println!("{marker} {:>4} | {}", n, lines[n - 1]);
    }
}

impl State {
    fn source_lines(&mut self, module: &str) -> Option<Vec<String>> {
        if let Some(cached) = self.source_cache.get(module) {
            return cached.clone();
        }
        let path = PathBuf::from(module);
        let mut candidates = vec![path.clone()];
        if path.extension().is_some_and(|e| e != "ys") {
            candidates.push(path.with_extension("ys"));
        }
        if path.extension().is_none() {
            candidates.push(path.with_extension("ys"));
        }
        if let Some(entry) = &self.entry_path {
            let ep = PathBuf::from(entry);
            if let Some(dir) = ep.parent() {
                candidates.push(dir.join(&path));
                if let Some(name) = path.file_name() {
                    candidates.push(dir.join(name));
                }
            }
        }
        let found = candidates
            .into_iter()
            .find_map(|p| std::fs::read_to_string(p).ok())
            .map(|text| text.lines().map(|l| l.to_string()).collect::<Vec<_>>());
        self.source_cache.insert(module.to_string(), found.clone());
        found
    }
}

// ============================================================================
// Command dispatch
// ============================================================================

fn read_line() -> String {
    print!("(ysdbg) ");
    // A terminal echoes the command and its newline for us. With a pipe on
    // either end nothing echoes, so terminate the prompt line here; program
    // output would otherwise be appended directly to `(ysdbg) ` and look lost.
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        println!();
    }
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) => {
            println!();
            eprintln!("(ysdbg) input closed; exiting debugger.");
            String::from("quit")
        }
        Err(e) => {
            println!();
            eprintln!("(ysdbg) cannot read input ({e}); exiting debugger.");
            String::from("quit")
        }
        Ok(_) => line,
    }
}

impl CliDebugger {
    fn dispatch(st: &mut State, ctx: &mut DebugContext<'_>, input: &str) -> Outcome {
        let trimmed = input.trim();
        let (cmd, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((c, r)) => (c, r.trim()),
            None => (trimmed, ""),
        };

        // A blank line only repeats a previous *resume*. Repeating the last
        // command after an error/inspection would silently continue execution
        // and make the debugger look unresponsive.
        let previous_was_resume = st.last_was_resume;
        st.last_was_resume = false;

        match cmd {
            "" => {
                if previous_was_resume {
                    Outcome::Resume(st.last_resume)
                } else {
                    Outcome::Stay
                }
            }
            "h" | "help" | "?" => {
                Self::print_help();
                Outcome::Stay
            }
            "c" | "cont" | "continue" | "r" | "run" => Outcome::Resume(Mode::Continue),
            "s" | "step" => Outcome::Resume(Mode::StepInto),
            "si" | "stepi" | "step-instr" => Outcome::Resume(Mode::StepInstruction),
            "n" | "next" | "so" => Outcome::Resume(Mode::StepOver),
            "o" | "out" | "finish" => Outcome::Resume(Mode::StepOut),
            "q" | "quit" | "exit" => Outcome::Quit,
            "bt" | "where" | "backtrace" => {
                Self::render_backtrace_marked(ctx, st.selected_frame);
                Outcome::Stay
            }
            "st" | "stack" => {
                Self::render_stack(ctx);
                Outcome::Stay
            }
            "f" | "frame" => {
                Self::command_frame(st, ctx, rest);
                Outcome::Stay
            }
            "l" | "list" => {
                Self::render_list(st, ctx, rest);
                Outcome::Stay
            }
            "i" | "info" => {
                match rest {
                    "" | "locals" => Self::render_locals(st, ctx, LocalsKind::Locals),
                    "args" | "arguments" => Self::render_locals(st, ctx, LocalsKind::Args),
                    "upvalues" | "upvalue" => Self::render_locals(st, ctx, LocalsKind::Upvalues),
                    "stack" => Self::render_stack(ctx),
                    "frame" => Self::render_frame(st, ctx),
                    other => println!("Unknown info topic '{other}'."),
                }
                Outcome::Stay
            }
            "p" | "print" => {
                match parse_print_spec(rest) {
                    Ok((fmt, name)) => Self::render_print(st, ctx, name, fmt),
                    Err(msg) => println!("{msg}"),
                }
                Outcome::Stay
            }
            c if c.starts_with("p/") || c.starts_with("print/") => {
                let format = c.split_once('/').map_or("", |(_, f)| f);
                match PrintFormat::parse(format) {
                    Some(fmt) => Self::render_print(st, ctx, rest, Some(fmt)),
                    None => println!(
                        "Unknown print format '/{format}'. Formats: x d u o t c f s a."
                    ),
                }
                Outcome::Stay
            }
            "set" => {
                Self::render_set(st, ctx, rest);
                Outcome::Stay
            }
            "b" | "break" => {
                Self::add_breakpoint(st, ctx, rest);
                Outcome::Stay
            }
            "d" | "delete" => {
                Self::delete_breakpoint(st, rest);
                Outcome::Stay
            }
            "bl" | "breakpoints" => {
                Self::list_breakpoints(st);
                Outcome::Stay
            }
            "dis" | "disasm" | "disassemble" => {
                Self::render_disasm(st, ctx, rest);
                Outcome::Stay
            }
            other => {
                println!("Unknown command '{other}'. Type 'h' for help.");
                Outcome::Stay
            }
        }
    }
}

// ============================================================================
// Unit tests for the pure decision logic
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use ys_core::module::{DebugInfo, ExceptionTable, Function, LineEntry};

    fn func() -> Function {
        let mut f = Function::new(
            "f".into(),
            1,
            1,
            vec![0, 0, 0, 0, 0],
            ExceptionTable::new(),
        );
        f.line_table = vec![
            LineEntry { offset: 0, line: 1 },
            LineEntry { offset: 2, line: 2 },
            LineEntry { offset: 4, line: 3 },
        ];
        f.debug_info = DebugInfo {
            locals: vec![
                LocalName {
                    slot: 0,
                    start_ip: 0,
                    end_ip: 5,
                    name: "n".into(),
                },
                LocalName {
                    slot: 1,
                    start_ip: 2,
                    end_ip: 5,
                    name: "x".into(),
                },
            ],
            upvalues: vec!["outer".into()],
        };
        f
    }

    #[test]
    fn line_lookup_uses_greatest_offset() {
        let f = func();
        assert_eq!(f.line_at(0), Some(1));
        assert_eq!(f.line_at(1), Some(1));
        assert_eq!(f.line_at(2), Some(2));
        assert_eq!(f.line_at(3), Some(2));
        assert_eq!(f.line_at(4), Some(3));
        assert_eq!(f.line_at(99), Some(3));
    }

    #[test]
    fn locals_are_filtered_by_ip() {
        let f = func();
        let at_start: Vec<_> = f.locals_at(0).iter().map(|l| l.name.as_str()).collect();
        assert_eq!(at_start, vec!["n"]);
        let later: Vec<_> = f.locals_at(2).iter().map(|l| l.name.as_str()).collect();
        assert_eq!(later, vec!["n", "x"]);
    }

    #[test]
    fn breakpoints_only_hit_at_statement_start() {
        let f = func();
        let st = State {
            mode: Mode::Continue,
            last_resume: Mode::StepInto,
            last_was_resume: true,
            anchor: None,
            breakpoints: vec![Breakpoint {
                id: 1,
                kind: BpKind::Line(2),
                module: None,
            }],
            next_bp_id: 2,
            stop_on_entry: true,
            started: true,
            selected_frame: 0,
            source_cache: HashMap::new(),
            entry_path: None,
        };
        assert_eq!(st.breakpoint_at("m", &f, 2), Some(1));
        // Same line, but not the first instruction of the statement.
        assert_eq!(st.breakpoint_at("m", &f, 3), None);
        let mut st = st;
        st.breakpoints[0].module = Some("other".into());
        assert_eq!(st.breakpoint_at("m", &f, 2), None);
    }

    #[test]
    fn print_formats_for_integers() {
        let v = Value::int(255);
        assert_eq!(format_value(v, PrintFormat::Hex), "0xff");
        assert_eq!(format_value(v, PrintFormat::Decimal), "255");
        assert_eq!(format_value(v, PrintFormat::Unsigned), "255");
        assert_eq!(format_value(v, PrintFormat::Octal), "0o377");
        assert_eq!(format_value(v, PrintFormat::Binary), "0b11111111");
        assert_eq!(format_value(v, PrintFormat::Float), "255");
        assert_eq!(format_value(Value::int(65), PrintFormat::Char), "'A'");
        assert_eq!(format_value(v, PrintFormat::Address), "0xff");

        let neg = Value::int(-1);
        assert_eq!(format_value(neg, PrintFormat::Hex), "0xffffffffffffffff");
        assert_eq!(format_value(neg, PrintFormat::Decimal), "-1");
        assert_eq!(
            format_value(neg, PrintFormat::Unsigned),
            "18446744073709551615"
        );
    }

    #[test]
    fn print_formats_for_other_scalars() {
        assert_eq!(format_value(Value::char('A'), PrintFormat::Hex), "0x41");
        assert_eq!(format_value(Value::char('A'), PrintFormat::Char), "'A'");
        assert_eq!(format_value(Value::bool(true), PrintFormat::Hex), "0x1");
        assert_eq!(format_value(Value::bool(false), PrintFormat::Decimal), "0");
        assert_eq!(format_value(Value::float(1.5), PrintFormat::Float), "1.5");
        assert_eq!(format_value(Value::float(1.5), PrintFormat::Decimal), "1");
        assert_eq!(
            format_value(Value::string("hi".to_string()), PrintFormat::String),
            "hi"
        );
    }

    #[test]
    fn break_spec_forms() {
        assert!(matches!(
            parse_break_spec("42"),
            Ok(BreakSpec::Line { line: 42, module: None })
        ));
        match parse_break_spec("prog.ys:12") {
            Ok(BreakSpec::Line { line: 12, module: Some(m) }) => assert_eq!(m, "prog.ys"),
            other => panic!("unexpected: {:?}", other.is_ok()),
        }
        match parse_break_spec("42 prog.ys") {
            Ok(BreakSpec::Line { line: 42, module: Some(m) }) => assert_eq!(m, "prog.ys"),
            _ => panic!("legacy form failed"),
        }
        match parse_break_spec("fibonacci") {
            Ok(BreakSpec::Func { name }) => assert_eq!(name, "fibonacci"),
            _ => panic!("func form failed"),
        }
        match parse_break_spec("0x2a") {
            Ok(BreakSpec::Addr { func: None, ip: 0x2a }) => {}
            _ => panic!("bare addr failed"),
        }
        match parse_break_spec("*0x10") {
            Ok(BreakSpec::Addr { func: None, ip: 0x10 }) => {}
            _ => panic!("star addr failed"),
        }
        match parse_break_spec("fibonacci:0x2a") {
            Ok(BreakSpec::Addr { func: Some(f), ip: 0x2a }) => assert_eq!(f, "fibonacci"),
            _ => panic!("func:addr failed"),
        }
        match parse_break_spec("fibonacci+0x10") {
            Ok(BreakSpec::Addr { func: Some(f), ip: 0x10 }) => assert_eq!(f, "fibonacci"),
            _ => panic!("func+addr failed"),
        }
        assert!(parse_break_spec("").is_err());
        assert!(parse_break_spec("a b c").is_err());
    }

    #[test]
    fn breakpoint_matching_kinds() {
        let f = func(); // name "f", RET at ip 0.., line table 0->1, 2->2, 4->3
        let mut st = State {
            mode: Mode::Continue,
            last_resume: Mode::StepInto,
            last_was_resume: true,
            anchor: None,
            breakpoints: vec![
                Breakpoint { id: 1, kind: BpKind::FuncEntry("f".into()), module: None },
                Breakpoint { id: 2, kind: BpKind::Addr { func: None, ip: 2 }, module: None },
                Breakpoint {
                    id: 3,
                    kind: BpKind::Addr { func: Some("f".into()), ip: 4 },
                    module: None,
                },
            ],
            next_bp_id: 4,
            stop_on_entry: true,
            started: true,
            selected_frame: 0,
            source_cache: HashMap::new(),
            entry_path: None,
        };
        // Function entry matches at ip 0 only.
        assert_eq!(st.breakpoint_at("m", &f, 0), Some(1));
        assert_eq!(st.breakpoint_at("m", &f, 1), None);
        // Address breakpoint matches its ip regardless of function.
        assert_eq!(st.breakpoint_at("m", &f, 2), Some(2));
        // Named address matches only in that function.
        assert_eq!(st.breakpoint_at("m", &f, 4), Some(3));
        // A different function name doesn't match the named address.
        let mut g = func();
        g.name = "g".into();
        assert_eq!(st.breakpoint_at("m", &g, 4), None);
        // Module filter excludes everything.
        st.breakpoints[0].module = Some("other".into());
        assert_eq!(st.breakpoint_at("m", &f, 0), None);
    }

    #[test]
    fn frame_index_parsing() {
        assert_eq!(parse_frame_index("1"), Some(1));
        assert_eq!(parse_frame_index("#2"), Some(2));
        assert_eq!(parse_frame_index("  3 "), Some(3));
        assert_eq!(parse_frame_index("2 extra"), Some(2));
        assert_eq!(parse_frame_index("abc"), None);
        assert_eq!(parse_frame_index(""), None);
        assert_eq!(parse_frame_index("-1"), None);
    }

    #[test]
    fn print_spec_parsing() {
        assert_eq!(
            parse_print_spec("/x n").unwrap(),
            (Some(PrintFormat::Hex), "n")
        );
        assert_eq!(
            parse_print_spec("/t").unwrap(),
            (Some(PrintFormat::Binary), "")
        );
        assert_eq!(parse_print_spec("n").unwrap(), (None, "n"));
        assert!(parse_print_spec("/q n").is_err());
        assert!(parse_print_spec("/").is_err());
    }

    #[test]
    fn literal_parsing() {
        assert_eq!(parse_literal("42"), Some(Value::int(42)));
        assert_eq!(parse_literal("1.5"), Some(Value::float(1.5)));
        assert_eq!(parse_literal("true"), Some(Value::bool(true)));
        assert_eq!(parse_literal("null"), Some(Value::null()));
        assert_eq!(parse_literal("\"hi\""), Some(Value::string("hi".into())));
        assert!(parse_literal("not a literal").is_none());
    }
}
