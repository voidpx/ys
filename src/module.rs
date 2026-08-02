pub struct Module {
    name: String,
    version: u16,
    num_constants: u32,
    num_functions: u32,
    constants: ConstantPool,
    functions: Vec<Function>,
}

pub struct Function {
    name: String,
    num_args: u32,
    num_upvalues: u32,
    instructions: Vec<u8>,
    exception_table: ExceptionTable,
}

pub struct ExceptionEntry {
    start_ip: u32,
    end_ip: u32,
    catch_ip: u32,
    finally_ip: Option<u32>,
}
pub struct ExceptionTable {
    entries: Vec<ExceptionEntry>,
}

pub enum Constant {
    Integer(i64),
    Float(f64),
    String(String),

}

pub struct ConstantPool {
    constants: Vec<Constant>,
}



impl Module {
    pub fn new(name: String, version: u16) -> Self {
        Module {
            name,
            version,
            num_constants: 0,
            num_functions: 0,
            constants: ConstantPool { constants: Vec::new() },
            functions: Vec::new(),
        }
    }

    pub fn load_function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.name == name)
    }

    pub fn add_constant(&mut self, constant: Constant) -> usize {
        self.constants.constants.push(constant);
        self.num_constants += 1;
        self.num_constants as usize - 1
    }

    pub fn add_function(&mut self, function: Function) -> usize {
        self.functions.push(function);
        self.num_functions += 1;
        self.num_functions as usize - 1
    }
}
