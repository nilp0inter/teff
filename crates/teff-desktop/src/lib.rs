mod commands;
mod error;

pub use commands::*;
pub use error::CommandError;

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            open_document,
            reload_document,
            add_comment,
            reply,
            reopen,
            resolve,
            suggest,
            add_suggestion,
            reattach,
            decide,
            apply_accepted,
            direct_edit,
            recover_document,
            git_status,
            git_repo_root,
            git_commit_signed,
            git_fetch_merge_main,
            git_push_main,
            semantic_merge,
            resolve_semantic_conflicts,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Teff desktop");
}
