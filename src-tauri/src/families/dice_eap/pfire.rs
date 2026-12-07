use firewire_dice_protocols::maudio::{
    OptIfaceMode, Pfire2626Protocol, PfireSpecificParams, StandaloneConverterMode,
};
use firewire_dice_protocols::tcat::extension::{
    caps_section::{ExtensionCaps, TcatExtensionCapsSectionOperation},
    ExtensionSections, TcatExtensionOperation, TcatExtensionSectionParamsOperation,
    TcatExtensionSectionPartialMutableParamsOperation,
};
use hinawa::prelude::FwNodeExtManual;
use serde::{Deserialize, Serialize};

use crate::transport::{dice::DiceTransport, discovery};

const TIMEOUT_MS: u32 = 200;
const PROFIRE_VENDOR_ID: u32 = 0x000d6c;
const PROFIRE_2626_MODEL_ID: u32 = 0x000010;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProFire2626Settings {
    pub hardware_volume: [bool; 4],
    pub adat_b_mode: String,
    pub standalone_mode: String,
}

pub fn get_settings(node_path: &str) -> Result<ProFire2626Settings, String> {
    let (_transport, _sections, _caps, params) = read_settings(node_path)?;
    Ok(to_settings(&params))
}

pub fn set_settings(
    node_path: &str,
    settings: ProFire2626Settings,
) -> Result<ProFire2626Settings, String> {
    let adat_b_mode = parse_adat_b_mode(&settings.adat_b_mode)?;
    let standalone_mode = parse_standalone_mode(&settings.standalone_mode)?;
    let (transport, sections, caps, mut current) = read_settings(node_path)?;
    let mut next = current;
    next.knob_assigns = settings.hardware_volume;
    next.opt_iface_b_mode = adat_b_mode;
    next.standalone_mode = standalone_mode;

    Pfire2626Protocol::update_extension_partial_params(
        transport.request(),
        transport.node(),
        &sections,
        &caps,
        &next,
        &mut current,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to update ProFire 2626 settings: {error}"))?;

    Ok(to_settings(&current))
}

fn read_settings(
    node_path: &str,
) -> Result<(DiceTransport, ExtensionSections, ExtensionCaps, PfireSpecificParams), String> {
    let device = discovery::device_info_for_path(node_path)?;
    if device.vendor_id != Some(PROFIRE_VENDOR_ID)
        || device.model_id != Some(PROFIRE_2626_MODEL_ID)
    {
        return Err("ProFire 2626 settings are unavailable for this device".to_owned());
    }

    let transport = DiceTransport::open(node_path)?;
    if let Some(expected_guid) = &device.guid {
        let rom = transport
            .node()
            .config_rom()
            .map_err(|error| format!("Failed to verify ProFire 2626 identity: {error}"))?;
        if discovery::parse_guid(rom).as_ref() != Some(expected_guid) {
            return Err("ProFire 2626 device identity changed; reconnect to the device".to_owned());
        }
    }

    let mut sections = ExtensionSections::default();
    Pfire2626Protocol::read_extension_sections(
        transport.request(),
        transport.node(),
        &mut sections,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to read ProFire 2626 extension sections: {error}"))?;

    let mut caps = ExtensionCaps::default();
    Pfire2626Protocol::read_extension_caps(
        transport.request(),
        transport.node(),
        &sections,
        &mut caps,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to read ProFire 2626 capabilities: {error}"))?;

    let mut params = PfireSpecificParams::default();
    Pfire2626Protocol::cache_extension_whole_params(
        transport.request(),
        transport.node(),
        &sections,
        &caps,
        &mut params,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to read ProFire 2626 settings: {error}"))?;

    Ok((transport, sections, caps, params))
}

fn to_settings(params: &PfireSpecificParams) -> ProFire2626Settings {
    ProFire2626Settings {
        hardware_volume: params.knob_assigns,
        adat_b_mode: match params.opt_iface_b_mode {
            OptIfaceMode::Adat => "adat",
            OptIfaceMode::Spdif => "spdif",
        }
        .to_owned(),
        standalone_mode: match params.standalone_mode {
            StandaloneConverterMode::AdDa => "ad_da",
            StandaloneConverterMode::AdOnly => "ad_only",
        }
        .to_owned(),
    }
}

fn parse_adat_b_mode(value: &str) -> Result<OptIfaceMode, String> {
    match value {
        "adat" => Ok(OptIfaceMode::Adat),
        "spdif" => Ok(OptIfaceMode::Spdif),
        _ => Err(format!("Unsupported ADAT B mode '{value}'")),
    }
}

fn parse_standalone_mode(value: &str) -> Result<StandaloneConverterMode, String> {
    match value {
        "ad_da" => Ok(StandaloneConverterMode::AdDa),
        "ad_only" => Ok(StandaloneConverterMode::AdOnly),
        _ => Err(format!("Unsupported standalone mode '{value}'")),
    }
}