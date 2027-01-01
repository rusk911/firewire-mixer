mod app;
mod desktop_integration;
pub mod commands;
pub mod debug_log;
pub mod families;
pub mod label_colors;
pub mod remote;
pub mod settings;
pub mod surface;
pub mod transport;

pub fn register_commands<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder.invoke_handler(tauri::generate_handler![
        commands::list_devices,
        commands::get_motu_mixer,
        commands::set_motu_mixer,
        commands::get_fireface_info,
        commands::get_fireface_meters,
        commands::get_fireface_mixer,
        commands::set_fireface_mixer,
        commands::get_fireface_clock,
        commands::set_fireface_clock,
        commands::get_debug_log,
        commands::get_mixer_state,
        commands::set_mixer_control,
        commands::get_dice_global_state,
        commands::get_dice_status,
        commands::set_dice_nickname,
        commands::set_dice_clock_source,
        commands::get_pfire2626_settings,
        commands::set_pfire2626_settings,
        commands::get_saffire_pro40_settings,
        commands::set_saffire_pro40_settings,
        commands::set_saffire_pro40_output_pad,
        commands::set_dice_sample_rate,
        commands::get_monitor_state,
        commands::set_monitor_control,
        commands::get_reverb_state,
        commands::set_reverb_control,
        commands::save_monitor_configuration,
        commands::get_matrix_state,
        commands::set_matrix_cell,
        commands::set_matrix_cells,
        commands::get_router_state,
        commands::get_router_routes,
        commands::set_route,
        commands::get_saved_mixer_state,
        commands::get_device_preferences,
        commands::set_device_hide_unused,
        commands::get_device_preset_catalog,
        commands::save_device_preset,
        commands::load_device_preset,
        commands::save_mixer_configuration,
        commands::stage_mixer_configuration,
        commands::discard_mixer_configuration,
        commands::start_meter_polling,
        commands::stop_meter_polling,
        settings::get_app_settings,
        settings::get_theme_catalog,
        settings::get_selected_theme,
        settings::set_theme,
        settings::export_theme,
        settings::set_compatibility_mode,
        settings::set_font_size,
        settings::set_websockets_enabled,
        settings::set_mackie_enabled,
        settings::set_mackie_device,
        settings::get_device_startup_settings,
        settings::set_device_startup_settings,
        desktop_integration::get_desktop_integration,
        desktop_integration::install_desktop_integration,
        desktop_integration::get_launch_on_startup,
        desktop_integration::set_launch_on_startup,
        surface::list_surface_devices,
        surface::surface_publish,
        remote::publish_remote_buses,
        remote::remote_url,
        remote::remote_server_running,
    ])
}

pub fn run(compatibility_mode: bool) {
    debug_log::initialize();
    app::run(register_commands(tauri::Builder::default())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(settings::SettingsRuntime::new(compatibility_mode)));
}