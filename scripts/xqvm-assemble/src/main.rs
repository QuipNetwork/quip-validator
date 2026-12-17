fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: quip-xqvm-assemble INPUT OUTPUT");
    let source = std::fs::read_to_string(&args[1]).expect("read assembly");
    let program = xqasm::assemble_source(&source).expect("assemble program");
    std::fs::write(&args[2], program.encode()).expect("write bytecode");
}
