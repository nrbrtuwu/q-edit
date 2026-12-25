//! Saves the project of the README's pictures, to open it in the program:
//! `QEDIT_DEMO=<folder of the example demo_footage> cargo run -p q-edit --example demo_project -- demo.qedit`
fn main() -> anyhow::Result<()> {
    let to = std::env::args().nth(1).unwrap_or_else(|| "demo.qedit".into());
    qedit_core::file::save(&q_edit::testing::sample(), std::path::Path::new(&to))
}
