//! The macOS and Linux app's entry point.

use deskwarden_mac::touch::TouchId;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    deskwarden_mac::linux::keep_to_this_user();
    // A test copy may be open beside the installed one.
    #[cfg(target_os = "linux")]
    let only = match deskwarden_core::app_profile::touches_the_installed_copy() {
        true => match deskwarden_mac::linux::only_copy() {
            Some(only) => only,
            None => return Ok(()),
        },
        false => deskwarden_mac::linux::OnlyCopy::unasked(),
    };
    let folder = deskwarden_core::app_profile::app_dirs().map(|dirs| dirs.config_dir);
    let store = folder.as_ref().map(|dir| dir.join(deskwarden_mac::sign_in::FILE_NAME));
    // Its own folder, emptied each time the app opens.
    let updates = deskwarden_core::app_profile::app_dirs().map(|dirs| dirs.cache_dir.join("updates"));
    let touch = TouchId::system(folder.map(|dir| dir.join(deskwarden_mac::touch::FILE_NAME)));
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Deskwarden")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size(deskwarden_mac::look::SMALLEST);
    #[cfg(target_os = "linux")]
    let viewport = viewport
        .with_app_id(deskwarden_mac::linux::APP_ID)
        // `frame` draws one.
        .with_decorations(false)
        .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../../assets/linux/deskwarden-256.png"))?);
    let options = eframe::NativeOptions {
        #[cfg(target_os = "linux")]
        viewport,
        #[cfg(not(target_os = "linux"))]
        viewport: viewport
            // Empty means "leave the bundle's own icon alone"; unset, eframe
            // puts its logo in the Dock.
            .with_icon(eframe::egui::IconData::default())
            // The window draws up to its top edge; macOS's three buttons float
            // over the rail. See `look::TITLE_BAR`.
            .with_title_shown(false)
            .with_titlebar_shown(false)
            .with_fullsize_content_view(true),
        #[cfg(target_os = "linux")]
        event_loop_builder: deskwarden_mac::linux::through_x11(),
        ..Default::default()
    };
    eframe::run_native(
        "Deskwarden",
        options,
        Box::new(move |cc| {
            let clip = deskwarden_mac::clip::Clip::system();
            let window = deskwarden_mac::window::MacWindow::new(&cc.egui_ctx, store, clip, touch);
            let window = window.speaking(&cc.egui_ctx, deskwarden_mac::language::system());
            let ctx = cc.egui_ctx.clone();
            #[cfg(not(target_os = "linux"))]
            let desktop = deskwarden_mac::desktop::Desktop::system(move || ctx.request_repaint());
            #[cfg(target_os = "linux")]
            let desktop = Some(deskwarden_mac::desktop::Desktop::on_linux(&only, move || ctx.request_repaint()));
            let window = window.on_desktop(desktop);
            let ctx = cc.egui_ctx.clone();
            let window = window.fill_with(deskwarden_mac::fill::Filler::system(move || ctx.request_repaint()));
            let ctx = cc.egui_ctx.clone();
            // Linux's packages are updated by what installed them.
            let updates = updates.filter(|_| !deskwarden_mac::ON_LINUX);
            let source = updates.and_then(|to| deskwarden_mac::update::Source::system(to, move || ctx.request_repaint()));
            let window = window.update_from(source);
            let ctx = cc.egui_ctx.clone();
            let window = window.listen_with(Box::new(move || {
                let ctx = ctx.clone();
                deskwarden_core::rest::notifications::HubListener::for_this_process_waking(move || ctx.request_repaint())
            }));
            // The real lookup, named here and nowhere else in this app.
            Ok(Box::new(window.scan_with(deskwarden_ui::breach_scan::live_check())))
        }),
    )?;
    Ok(())
}
