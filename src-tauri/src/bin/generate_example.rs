use rosforge_lib::codegen::apply_generate;
use rosforge_lib::project::{build_talker_listener_example, save_project};
use std::collections::BTreeMap;
use std::env;
use std::process;

fn main() {
    let args: Vec<String> = env::args().collect();
    let workspace_path = args
        .get(1)
        .map(String::as_str)
        .unwrap_or("/tmp/rosforge_ci_ws");

    let project = build_talker_listener_example(workspace_path, "RosForge CI", "ci@rosforge.dev");
    if let Err(err) = save_project(&project) {
        eprintln!("Failed to save example project to '{workspace_path}': {err}");
        process::exit(1);
    }

    match apply_generate(&project, &BTreeMap::new()) {
        Ok(result) => {
            println!(
                "Generated {} files into '{}'",
                result.written_files.len(),
                result.project.workspace_path
            );
            for path in &result.written_files {
                println!("  + {path}");
            }
        }
        Err(err) => {
            eprintln!("Code generation failed: {err}");
            process::exit(1);
        }
    }
}
