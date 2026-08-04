mod vm;
mod assembler;
mod compiler;
mod module;

use std::env;
use std::fs;
use std::process;

fn print_usage() {
    println!("Usage:");
    println!("  ys <source-file> [--debug]                    Compile and run a YS source file");
    println!("  ys compile <src-file>                          Compile YS source to assembly");
    println!("  ys assemble <src-file> <dest-file> [--debug]   Assemble into bytecode");
    println!("  ys run <bin-file> [--debug]                    Run compiled bytecode");
    println!("  ys run-asm <src-file> [--debug]                Assemble and run assembly");
    println!("  ys run-ys <src-file> [--debug]                 Compile, assemble, and run YS source");
    println!("\nFlags:");
    println!("  --debug   Enable verbose instruction tracing and GC prints");
}

/// Shared VM execution: set up debug / GC threshold, run, print dump.
fn execute_bytecode(bytecode: Vec<u8>, debug: bool) {
    let mut virtual_machine = vm::VM::new(bytecode);
    virtual_machine.debug = debug;
    virtual_machine.heap.gc_threshold = if debug { 5 } else { 20 };

    println!("Executing VM...");
    match virtual_machine.run() {
        Ok(exit_code) => {
            println!("Execution completed successfully.");
            print_vm_dump(&virtual_machine);
            process::exit(exit_code as i32);
        }
        Err(e) => {
            eprintln!("VM Runtime Error: {}", e);
            print_vm_dump(&virtual_machine);
            process::exit(1);
        }
    }
}

/// Compile + assemble + run a YS source file.
fn run_ys_file(path: &str, debug: bool) {
    println!("Compiling: {}", path);
    let assembly = match compiler::compile_file(path) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Compiler Error: {}", e);
            process::exit(1);
        }
    };

    println!("Assembling...");
    let bytecode = match assembler::assemble(&assembly) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Assembler Error:\n{}", e);
            process::exit(1);
        }
    };

    execute_bytecode(bytecode, debug);
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        process::exit(1);
    }

    let cmd = &args[1];
    let mut debug = false;
    for arg in &args {
        if arg == "--debug" {
            debug = true;
        }
    }

    match cmd.as_str() {
        "compile" => {
            if args.len() < 3 {
                print_usage();
                process::exit(1);
            }
            match compiler::compile_file(&args[2]) {
                Ok(assembly) => {
                    println!("{}", assembly);
                }
                Err(e) => {
                    eprintln!("Compiler Error: {}", e);
                    process::exit(1);
                }
            }
        }
        "assemble" => {
            if args.len() < 4 {
                print_usage();
                process::exit(1);
            }
            let src = &args[2];
            let dest = &args[3];
            
            println!("Reading assembly from: {}", src);
            let source = match fs::read_to_string(src) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error reading source file '{}': {}", src, e);
                    process::exit(1);
                }
            };

            println!("Assembling...");
            match assembler::assemble(&source) {
                Ok(bytecode) => {
                    if let Err(e) = fs::write(dest, &bytecode) {
                        eprintln!("Error writing bytecode to '{}': {}", dest, e);
                        process::exit(1);
                    }
                    println!("Successfully assembled to '{}' ({} bytes)", dest, bytecode.len());
                }
                Err(e) => {
                    eprintln!("Assembler Error:\n{}", e);
                    process::exit(1);
                }
            }
        }
        "run" => {
            if args.len() < 3 {
                print_usage();
                process::exit(1);
            }
            let bin = &args[2];
            println!("Loading bytecode from: {}", bin);
            let bytecode = match fs::read(bin) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Error reading binary file '{}': {}", bin, e);
                    process::exit(1);
                }
            };

            execute_bytecode(bytecode, debug);
        }
        "run-asm" => {
            if args.len() < 3 {
                print_usage();
                process::exit(1);
            }
            let src = &args[2];
            println!("Reading assembly from: {}", src);
            let source = match fs::read_to_string(src) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error reading source file '{}': {}", src, e);
                    process::exit(1);
               } 
            };

            println!("Assembling...");
            let bytecode = match assembler::assemble(&source) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("Assembler Error:\n{}", e);
                    process::exit(1);
                }
            };

            execute_bytecode(bytecode, debug);
        }
        "run-ys" => {
            if args.len() < 3 {
                print_usage();
                process::exit(1);
            }
            run_ys_file(&args[2], debug);
        }
        _ => {
            // Default: treat as a YS source file to compile and run
            run_ys_file(cmd, debug);
        }
    }
}

fn print_vm_dump(vm: &vm::VM) {
    println!("\n================ VM FINAL STATE ================");
    println!("Instruction Pointer (IP): {}", vm.ip());
    println!("Status:                   {}", if vm.halted { "HALTED" } else { "RUNNING" });
    println!("\n[Operand Stack] (len={}):", vm.stack.len());
    if vm.stack.is_empty() {
        println!("  (empty)");
    } else {
        for (i, val) in vm.stack.data.iter().enumerate() {
            println!("  [{}] {}", i, val.format(&vm.heap));
        }
    }

    println!("\n[Call Stack] (len={}):", vm.call_stack.len());
    for (i, frame) in vm.call_stack.iter().enumerate() {
        let vars_str: Vec<String> = frame.local_variables.iter()
            .map(|v| v.0.format(&vm.heap))
            .collect();
        println!("  [{}] Return Addr: {}, Locals: [{}]", i, frame.return_address, vars_str.join(", "));
    }

    println!("\n[Heap Objects] (active={}):", vm.heap.objects.len() - vm.heap.free_list.len());
    let mut active_count = 0;
    for (idx, obj) in vm.heap.objects.iter().enumerate() {
        match obj {
            vm::HeapObject::Free => {}
            vm::HeapObject::String(s) => {
                println!("  Heap[{}] String: \"{}\"", idx, s);
                active_count += 1;
            }
            vm::HeapObject::Object(map) => {
                let mut parts = Vec::new();
                for (k, v) in map {
                    parts.push(format!("\"{}\": {}", k, v.format(&vm.heap)));
                }
                parts.sort();
                println!("  Heap[{}] Object: {{ {} }}", idx, parts.join(", "));
                active_count += 1;
            }
            vm::HeapObject::ByteArray(bytes) => {
                println!("  Heap[{}] ByteArray: <{} bytes>", idx, bytes.len());
                active_count += 1;
            }
            vm::HeapObject::Closure(closure) => {
                println!("  Heap[{}] Closure: func_addr=0x{:x}, captures={}", idx, closure.function_address, closure.upvalues.len());
                active_count += 1;
            }
            _ => {
                println!("  Heap[{}] Other: {:?}", idx, obj);
                active_count += 1;
            }
        }
    }
    if active_count == 0 {
        println!("  (none)");
    }
    println!("================================================\n");
}
