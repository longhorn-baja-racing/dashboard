//! Export a log as lbr-csv: `cargo run -p lbr-core --example export_csv -- IN.lbrlog OUT.csv`

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&args[1]).unwrap();
    let (cat, _) = lbr_core::session::catalog_for_log(&data, Some(std::path::Path::new(&args[1]))).unwrap();
    std::fs::write(&args[2], lbr_core::csv::export_csv(&cat, &data).unwrap()).unwrap();
}
