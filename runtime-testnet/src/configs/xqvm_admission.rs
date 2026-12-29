//! XQVM program admission. Runtime 121 paused it (e40cfba) with a base call
//! filter refusing `Xqvm.store_program`; runtime 122 lifts the pause and
//! admission is open on every dispatch path. The tests pin that: each path
//! the pause covered reaches pallet-xqvm, which stores a structurally valid
//! program and refuses an invalid or over-limit one with its own error.
#[cfg(test)]
mod tests;
