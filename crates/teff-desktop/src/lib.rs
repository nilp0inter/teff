mod commands;
mod error;
mod workspace;

pub use commands::*;
pub use error::CommandError;
pub use workspace::{
    DocumentChangedPayload, DocumentFingerprint, DocumentWatcher, GitCommitSummary,
    GitIdentityView, WorkspaceFileEntry, WorkspaceListing,
};

#[cfg(target_os = "linux")]
fn ensure_valid_gtk_dpi() {
    if gtk::init().is_ok() {
        use gtk::prelude::GtkSettingsExt;
        if let Some(settings) = gtk::Settings::default()
            && settings.gtk_xft_dpi() <= 0
        {
            settings.set_gtk_xft_dpi(96 * 1024);
        }
        if let Some(screen) = gdk::Screen::default()
            && screen.resolution() <= 0.0
        {
            screen.set_resolution(96.0);
        }
    }
}

pub fn run() {
    #[cfg(target_os = "linux")]
    ensure_valid_gtk_dpi();

    let watcher = DocumentWatcher::default();
    let setup_watcher = watcher.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(watcher)
        .setup(move |app| {
            setup_watcher.spawn(app.handle().clone());
            Ok(())
        })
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
            review,
            recover_document,
            git_status,
            git_repo_root,
            git_commit_signed,
            git_fetch_merge_main,
            git_push_main,
            semantic_merge,
            resolve_semantic_conflicts,
            default_workspace_path,
            list_workspace_files,
            create_document,
            create_directory,
            rename_document,
            git_user_identity,
            git_remotes,
            git_recent_commits,
            document_fingerprint,
            watch_document,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Teff desktop");
}
