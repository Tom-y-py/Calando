use std::cell::RefCell;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::rc::Rc;

use calando_core::control::{Command, CoreHandle, Imported};
use rfd::FileDialog;
use slint::ComponentHandle;

use crate::{AppWindow, thousands, with_playlists};

type Chosen = Box<dyn FnOnce(Vec<PathBuf>)>;

thread_local! {
    /// What to do with the files, while the desktop's file window is open; one at a time.
    static WAITING: RefCell<Option<Chosen>> = const { RefCell::new(None) };
}

/// "Import .m3u..." and "Export as .m3u" (docs/design.md section 8).
pub fn callbacks(app: &AppWindow, core: &Rc<CoreHandle>) {
    let (c, w) = (core.clone(), app.as_weak());
    app.on_import_playlists(move || {
        let app = w.unwrap();
        let at = app.get_node_focus().into();
        let folder = with_playlists(|p| p.is_folder(at).then_some(at)).flatten();
        let dialog = FileDialog::new()
            .set_title("Import .m3u")
            .add_filter("Playlists", &["m3u", "m3u8", "M3U", "M3U8"]);
        let c = c.clone();
        let import = move |files| c.send(Command::ImportPlaylists { files, folder });
        let pick = |dialog: FileDialog| dialog.pick_files().unwrap_or_default();
        show(&app, dialog, pick, Box::new(import));
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_export_playlist(move |id| {
        let playlist = id.into();
        let name = with_playlists(|p| p.name(playlist)).unwrap_or_default();
        let dialog = FileDialog::new()
            .set_title(format!("Export {name}"))
            .set_file_name(format!("{}.m3u8", name.replace('/', "-")));
        let c = c.clone();
        let export = move |files: Vec<PathBuf>| {
            for file in files {
                c.send(Command::ExportPlaylist { playlist, file });
            }
        };
        let pick = |dialog: FileDialog| dialog.save_file().into_iter().collect();
        show(&w.unwrap(), dialog, pick, Box::new(export));
    });
}

/// Opens the desktop's file window on a thread of its own, as it waits for the user. Cancel
/// gives no files; so does a desktop without a file window, which rfd cannot tell apart.
fn show(app: &AppWindow, dialog: FileDialog, pick: fn(FileDialog) -> Vec<PathBuf>, chosen: Chosen) {
    if WAITING.with_borrow(Option::is_some) {
        return;
    }
    WAITING.set(Some(chosen));
    let dialog = dialog.set_parent(&app.window().window_handle());
    let w = app.as_weak();
    std::thread::spawn(move || {
        // A crash in there would leave WAITING set, and no file window would open again.
        let files = std::panic::catch_unwind(AssertUnwindSafe(|| pick(dialog))).unwrap_or_default();
        let _ = w.upgrade_in_event_loop(move |_| {
            if let Some(chosen) = WAITING.take()
                && !files.is_empty()
            {
                chosen(files);
            }
        });
    });
}

/// "Imported Road trip: 40 of 42 tracks found, 2 missing"
pub fn imported_text(made: &[Imported], failed: &[String]) -> String {
    let sum = |count: fn(&Imported) -> usize| made.iter().map(count).sum::<usize>();
    let (found, missing, addresses) = (sum(|i| i.found), sum(|i| i.missing), sum(|i| i.addresses));
    let what = match made {
        [one] => one.name.clone(),
        many => format!("{} playlists", many.len()),
    };
    let mut text = format!(
        "Imported {what}: {} of {} tracks found",
        thousands(found),
        thousands(found + missing)
    );
    if missing > 0 {
        text += &format!(", {} missing", thousands(missing));
    }
    match addresses {
        0 => {}
        1 => text += ", 1 web address skipped",
        n => text += &format!(", {} web addresses skipped", thousands(n)),
    }
    match failed {
        [] => {}
        [why] => text += &format!(". {why}"),
        many => text += &format!(". Could not import {} files", many.len()),
    }
    text
}

/// "Exported Road trip, 42 tracks"
pub fn exported_text(name: &str, tracks: usize) -> String {
    match tracks {
        1 => format!("Exported {name}, 1 track"),
        n => format!("Exported {name}, {} tracks", thousands(n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn imported(name: &str, found: usize, missing: usize, addresses: usize) -> Imported {
        Imported {
            id: 1,
            name: name.to_string(),
            found,
            missing,
            addresses,
        }
    }

    #[test]
    fn an_import_says_what_was_found_and_only_what_went_wrong() {
        let road = imported("Road trip", 40, 2, 0);
        assert_eq!(
            imported_text(std::slice::from_ref(&road), &[]),
            "Imported Road trip: 40 of 42 tracks found, 2 missing"
        );
        assert_eq!(
            imported_text(&[imported("Mix", 3, 0, 1)], &[]),
            "Imported Mix: 3 of 3 tracks found, 1 web address skipped"
        );
        assert_eq!(
            imported_text(
                &[road, imported("Mix", 1960, 0, 2)],
                &["Could not import Bad.m3u: why".to_string()]
            ),
            "Imported 2 playlists: 2,000 of 2,002 tracks found, 2 missing, \
             2 web addresses skipped. Could not import Bad.m3u: why"
        );
    }
}
