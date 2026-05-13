//! Standalone binary: generate ../src-ui/src/bindings.ts from the tauri-specta
//! command registry. Invoked from npm scripts or manually during dev.
//!
//! Output paths are split per feature so harness commands never pollute the
//! production type surface:
//!  - default features → `src-ui/src/bindings.ts` (production)
//!  - `--features e2e-harness` → `src-ui/src/bindings.e2e.ts` (test driver)

fn main() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let filename = if cfg!(feature = "e2e-harness") {
        "bindings.e2e.ts"
    } else {
        "bindings.ts"
    };
    let out = manifest_dir
        .join("..")
        .join("src-ui")
        .join("src")
        .join(filename);
    let builder = anti_interview_lib::build_specta();
    builder
        .export(specta_typescript::Typescript::default(), &out)
        .expect("failed to export bindings");
    println!("bindings exported to {}", out.display());
}
