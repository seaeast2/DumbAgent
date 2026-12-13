use crate::settings::read as parse;
fn main() {
    // read() is not a call.
    let _ = "read()";
    parse();
    crate::example::read();
}
