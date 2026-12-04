#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OpCode {
    // ── Misc / Control ──
    NOP = 0x00,
    HALT = 0x01,

    // ── Stack ──
    POP = 0x02,
    DUP = 0x03,

    // ── Constants & Variables ──
    CONST = 0x04,
    CONST_0 = 0x05,
    CONST_1 = 0x06,
    CONST_2 = 0x07,
    CONST_3 = 0x08,
    CONST_4 = 0x09,
    CONST_5 = 0x0A,
    CONST_6 = 0x0B,
    CONST_7 = 0x0C,
    CONST_8 = 0x0D,
    CONST_9 = 0x0E,

    CONST_TRUE = 0x0F,
    CONST_FALSE = 0x10,

    CONST_CHAR = 0x11,

    CONST_NULL = 0x12,

    // ── load/store --
    LOAD = 0x13,
    STORE = 0x14,
    LOAD_UPVALUE = 0x15,
    STORE_UPVALUE = 0x16,

    // ── Arithmetic ──
    ADD = 0x17,
    SUB = 0x18,
    MUL = 0x19,
    DIV = 0x1A,
    MOD = 0x1B,

    // ── Comparison ──
    EQ = 0x1C,
    LT = 0x1D,

    // ── Bitwise / Logical ──
    AND = 0x1E,
    OR = 0x1F,
    XOR = 0x20,
    NOT = 0x21,
    SHL = 0x22,
    SHR = 0x23,

    // ── Logical shift ──
    /// `>>>` logical (unsigned) shift right.
    LSHR = 0x24,

    // ── Control Flow ──
    JMP = 0x25,
    JZ = 0x26,
    CALL = 0x27,
    RET = 0x28,

    // ── Make closures ──
    CLOSURE = 0x29,

    // ── Objects ──
    NEW_OBJ = 0x2A,
    GET_ATTR = 0x2B,
    SET_ATTR = 0x2C,

    EXIT_BLOCK = 0x2D,

    // ── Arrays ──
    NEW_ARRAY = 0x2E,
    // ARRAY_LEN = 0x2E,
    // ARRAY_GET = 0x2F,
    // ARRAY_SET = 0x30,
    // ARRAY_PUSH = 0x31,

    // ── Exceptions ──
    THROW = 0x33,
    
    CALL_FINALLY = 0x34,
    EXIT_FINALLY = 0x35,
    
    // ── Ranges & Iterators ──
    /// `a .. b` (exclusive): pop end, pop start, push RangeRef.
    RANGE = 0x36,
    // /// `a ..= b` (inclusive): pop end, pop start, push RangeRef.
    // RANGE_INC = 0x37,
    // /// Reverse an iterable (range/array): pop value, push reversed value.
    // REVERSE = 0x38,
    /// Pop an iterable, push a fresh IteratorRef over it.
    ITER_NEW = 0x39,
    /// Pop an IteratorRef, push next element + Bool(true), or just Bool(false) when exhausted.
    // ITER_NEXT = 0x3A,
    
    // Y routine
    YR = 0x3B,
    AWAIT = 0x3C,
    // ── Modules ──
    LOAD_MODULE = 0x40,

}

impl ToString for OpCode {
    fn to_string(&self) -> String {
        match self {
            OpCode::NOP => stringify!(NOP).to_string(),
            OpCode::HALT => stringify!(HALT).to_string(),
            OpCode::POP => stringify!(POP).to_string(),
            OpCode::DUP => stringify!(DUP).to_string(),
            OpCode::CONST => stringify!(CONST).to_string(),
            OpCode::CONST_0 => stringify!(CONST_0).to_string(),
            OpCode::CONST_1 => stringify!(CONST_1).to_string(),
            OpCode::CONST_2 => stringify!(CONST_2).to_string(),
            OpCode::CONST_3 => stringify!(CONST_3).to_string(),
            OpCode::CONST_4 => stringify!(CONST_4).to_string(),
            OpCode::CONST_5 => stringify!(CONST_5).to_string(),
            OpCode::CONST_6 => stringify!(CONST_6).to_string(),
            OpCode::CONST_7 => stringify!(CONST_7).to_string(),
            OpCode::CONST_8 => stringify!(CONST_8).to_string(),
            OpCode::CONST_9 => stringify!(CONST_9).to_string(),
            OpCode::CONST_TRUE => stringify!(CONST_TRUE).to_string(),
            OpCode::CONST_FALSE => stringify!(CONST_FALSE).to_string(),
            OpCode::CONST_NULL => stringify!(CONST_NULL).to_string(),
            OpCode::CONST_CHAR => stringify!(CONST_CHAR).to_string(),

            OpCode::LOAD => stringify!(LOAD).to_string(),
            OpCode::STORE => stringify!(STORE).to_string(),
            OpCode::LOAD_UPVALUE => stringify!(LOAD_UPVALUE).to_string(),
            OpCode::STORE_UPVALUE => stringify!(STORE_UPVALUE).to_string(),
            OpCode::ADD => stringify!(ADD).to_string(),
            OpCode::SUB => stringify!(SUB).to_string(),
            OpCode::MUL => stringify!(MUL).to_string(),
            OpCode::DIV => stringify!(DIV).to_string(),
            OpCode::MOD => stringify!(MOD).to_string(),
            OpCode::EQ => stringify!(EQ).to_string(),
            OpCode::LT => stringify!(LT).to_string(),
            OpCode::AND => stringify!(AND).to_string(),
            OpCode::OR => stringify!(OR).to_string(),
            OpCode::XOR => stringify!(XOR).to_string(),
            OpCode::NOT => stringify!(NOT).to_string(),
            OpCode::SHL => stringify!(SHL).to_string(),
            OpCode::SHR => stringify!(SHR).to_string(),
            OpCode::LSHR => stringify!(LSHR).to_string(),
            OpCode::JMP => stringify!(JMP).to_string(),
            OpCode::JZ => stringify!(JZ).to_string(),
            OpCode::CALL => stringify!(CALL).to_string(),
            OpCode::RET => stringify!(RET).to_string(),
            OpCode::CLOSURE => stringify!(CLOSURE).to_string(),
            OpCode::NEW_OBJ => stringify!(NEW_OBJ).to_string(),
            OpCode::GET_ATTR => stringify!(GET_ATTR).to_string(),
            OpCode::SET_ATTR => stringify!(SET_ATTR).to_string(),

            OpCode::EXIT_BLOCK => stringify!(EXIT_BLOCK).to_string(),

            // OpCode::OBJECT_KEYS => stringify!(OBJECT_KEYS).to_string(),
            OpCode::NEW_ARRAY => stringify!(NEW_ARRAY).to_string(),
            // OpCode::ARRAY_LEN => stringify!(ARRAY_LEN).to_string(),
            // OpCode::ARRAY_GET => stringify!(ARRAY_GET).to_string(),
            // OpCode::ARRAY_SET => stringify!(ARRAY_SET).to_string(),
            // OpCode::ARRAY_PUSH => stringify!(ARRAY_PUSH).to_string(),
            // OpCode::TOSTR => stringify!(NTOSTROP).to_string(),
            // OpCode::IS_OBJ => stringify!(IS_OBJ).to_string(),
            OpCode::THROW => stringify!(THROW).to_string(),
            OpCode::CALL_FINALLY => stringify!(CALL_FINALLY).to_string(),
            OpCode::EXIT_FINALLY => stringify!(EXIT_FINALLY).to_string(),
            OpCode::LOAD_MODULE => stringify!(LOAD_MODULE).to_string(),
            OpCode::RANGE => stringify!(RANGE).to_string(),
            // OpCode::RANGE_INC => stringify!(RANGE_INC).to_string(),
            // OpCode::REVERSE => stringify!(REVERSE).to_string(),
            OpCode::ITER_NEW => stringify!(ITER_NEW).to_string(),
            // OpCode::ITER_NEXT => stringify!(ITER_NEXT).to_string(),
            OpCode::YR => stringify!(YR).to_string(),
            OpCode::AWAIT => stringify!(AWAIT).to_string(),
        }
    }
}

impl TryFrom<u8> for OpCode {
    type Error = String;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            // ── Misc / Control ──
            0x00 => Ok(OpCode::NOP),
            0x01 => Ok(OpCode::HALT),
            // ── Stack ──
            0x02 => Ok(OpCode::POP),
            0x03 => Ok(OpCode::DUP),
            // ── Constants & Variables ──
            0x04 => Ok(OpCode::CONST),
            0x05 => Ok(OpCode::CONST_0),
            0x06 => Ok(OpCode::CONST_1),
            0x07 => Ok(OpCode::CONST_2),
            0x08 => Ok(OpCode::CONST_3),
            0x09 => Ok(OpCode::CONST_4),
            0x0A => Ok(OpCode::CONST_5),
            0x0B => Ok(OpCode::CONST_6),
            0x0C => Ok(OpCode::CONST_7),
            0x0D => Ok(OpCode::CONST_8),
            0x0E => Ok(OpCode::CONST_9),
            0x0F => Ok(OpCode::CONST_TRUE),
            0x10 => Ok(OpCode::CONST_FALSE),
            0x11 => Ok(OpCode::CONST_CHAR),

            0x12 => Ok(OpCode::CONST_NULL),
            0x13 => Ok(OpCode::LOAD),
            0x14 => Ok(OpCode::STORE),
            0x15 => Ok(OpCode::LOAD_UPVALUE),
            0x16 => Ok(OpCode::STORE_UPVALUE),
            // ── Arithmetic ──
            0x17 => Ok(OpCode::ADD),
            0x18 => Ok(OpCode::SUB),
            0x19 => Ok(OpCode::MUL),
            0x1A => Ok(OpCode::DIV),
            0x1B => Ok(OpCode::MOD),
            // ── Comparison ──
            0x1C => Ok(OpCode::EQ),
            0x1D => Ok(OpCode::LT),
            // ── Bitwise / Logical ──
            0x1E => Ok(OpCode::AND),
            0x1F => Ok(OpCode::OR),
            0x20 => Ok(OpCode::XOR),
            0x21 => Ok(OpCode::NOT),
            0x22 => Ok(OpCode::SHL),
            0x23 => Ok(OpCode::SHR),
            0x24 => Ok(OpCode::LSHR),

            // ── Control Flow ──
            0x25 => Ok(OpCode::JMP),
            0x26 => Ok(OpCode::JZ),
            0x27 => Ok(OpCode::CALL),
            0x28 => Ok(OpCode::RET),
            // ── Closures ──
            0x29 => Ok(OpCode::CLOSURE),
            // ── Objects ──
            0x2A => Ok(OpCode::NEW_OBJ),
            0x2B => Ok(OpCode::GET_ATTR),
            0x2C => Ok(OpCode::SET_ATTR),

            0x2D => Ok(OpCode::EXIT_BLOCK),
            // 0x2C => Ok(OpCode::OBJECT_KEYS),

            // ── Arrays ──
            0x2E => Ok(OpCode::NEW_ARRAY),
            // 0x2E => Ok(OpCode::ARRAY_LEN),
            // 0x2F => Ok(OpCode::ARRAY_GET),
            // 0x30 => Ok(OpCode::ARRAY_SET),
            // 0x31 => Ok(OpCode::ARRAY_PUSH),
            // ── Type / Conversion ──
            // 0x31 => Ok(OpCode::TOSTR),
            // 0x32 => Ok(OpCode::IS_OBJ),
            // ── Exceptions ──
            0x33 => Ok(OpCode::THROW),
            // 0x27 => Ok(OpCode::TRY),
            // 0x28 => Ok(OpCode::CATCH_POP),
            0x34 => Ok(OpCode::CALL_FINALLY),
            0x35 => Ok(OpCode::EXIT_FINALLY),
            // ── Ranges & Iterators ──
            0x36 => Ok(OpCode::RANGE),
            // 0x37 => Ok(OpCode::RANGE_INC),
            // 0x38 => Ok(OpCode::REVERSE),
            0x39 => Ok(OpCode::ITER_NEW),
            // 0x3A => Ok(OpCode::ITER_NEXT),
            
            // YR
            0x3B => Ok(OpCode::YR),
            0x3C => Ok(OpCode::AWAIT),
            // ── Modules ──
            0x40 => Ok(OpCode::LOAD_MODULE),
            _ => Err(format!("Invalid opcode: 0x{:02X}", value)),
        }
    }
}