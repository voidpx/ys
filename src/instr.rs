#![allow(dead_code)]
pub const NOP: u8 = 0x00;
pub const CONST: u8 = 0x01;
pub const LOAD: u8 = 0x02;
pub const STORE: u8 = 0x03;
pub const POP: u8 = 0x04;
pub const ADD: u8 = 0x05;
pub const SUB: u8 = 0x06;
pub const MUL: u8 = 0x07;
pub const DIV: u8 = 0x08;
pub const EQ: u8 = 0x09;
pub const LT: u8 = 0x0A;
pub const CALL: u8 = 0x0B;
pub const RET: u8 = 0x0C;
pub const JZ: u8 = 0x0D;
pub const JMP: u8 = 0x0E;
pub const HALT: u8 = 0x0F;
pub const DUP: u8 = 0x10;
pub const NEW_OBJ: u8 = 0x11;
pub const GET_ATTR: u8 = 0x12;
pub const SET_ATTR: u8 = 0x13;
pub const AND: u8 = 0x14;
pub const OR: u8 = 0x15;
pub const XOR: u8 = 0x16;
pub const NOT: u8 = 0x17;
pub const SHL: u8 = 0x18;
pub const SHR: u8 = 0x19;
pub const THROW: u8 = 0x1A;
pub const TRY: u8 = 0x1B;
pub const CATCH_POP: u8 = 0x1C;
pub const GLOAD: u8 = 0x1D;      // Load global variable
pub const GSTORE: u8 = 0x1E;     // Store global variable
pub const CLOSURE: u8 = 0x1F;    // Create closure
pub const CALL_CLOSURE: u8 = 0x20; // Call closure

pub const MAX_INSTR: u8 = CALL_CLOSURE;

pub fn check_instruction(instruction: u8) -> bool {
    instruction <= MAX_INSTR
}