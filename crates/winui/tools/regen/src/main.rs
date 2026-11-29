//! Regenerates `src/bindings.rs` from the Windows App SDK metadata.
//!
//! Usage (see `regen.sh`, which downloads the NuGet packages first):
//! `cargo run --release --manifest-path tools/regen/Cargo.toml -- <winmd-dir> <out-file>`

fn main() {
    let mut args = std::env::args().skip(1);
    let winmd = args.next().expect("winmd directory");
    let out = args.next().expect("output file");
    let filter = concat!(env!("CARGO_MANIFEST_DIR"), "/filter.txt");

    windows_bindgen::builder()
        .input(winmd)
        .input_default()
        .output(out)
        .implements([
            "Microsoft.UI.Xaml.IApplicationOverrides",
            "Microsoft.UI.Xaml.Markup.IXamlMetadataProvider",
        ])
        .compose("Microsoft.UI.Xaml.Application")
        .minimal()
        .flat()
        .filter_file(filter)
        .write();
}
