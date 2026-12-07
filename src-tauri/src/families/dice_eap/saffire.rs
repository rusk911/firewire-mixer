use firewire_dice_protocols::focusrite::{
    spro40::SPro40Protocol, OpticalOutIfaceMode, SaffireproIoParams,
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
const FOCUSRITE_VENDOR_ID: u32 = 0x00130e;
const SAFFIRE_PRO_40_MODELS: [u32; 3] = [0x000005, 0x000007, 0x0000de];

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SaffirePro40Settings {
    pub analog_output_1_2_pad: bool,
    pub optical_output_mode: String,
}

pub fn get_settings(node_path: &str) -> Result<SaffirePro40Settings, String> {
    let (_transport, _sections, _caps, params) = read_settings(node_path)?;
    Ok(to_settings(&params))
}

pub fn set_settings(
    node_path: &str,
    settings: SaffirePro40Settings,
) -> Result<SaffirePro40Settings, String> {
    let optical_output_mode = parse_optical_output_mode(&settings.optical_output_mode)?;
    let (transport, sections, caps, mut current) = read_settings(node_path)?;
    let mut next = current;
    next.analog_out_0_1_pad = settings.analog_output_1_2_pad;
    next.opt_out_iface_mode = optical_output_mode;

    SPro40Protocol::update_extension_partial_params(
        transport.request(),
        transport.node(),
        &sections,
        &caps,
        &next,
        &mut current,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to update Saffire PRO 40 settings: {error}"))?;

    Ok(to_settings(&current))
}

pub fn set_output_pad(node_path: &str, enabled: bool) -> Result<bool, String> {
    let (transport, sections, caps, mut current) = read_settings(node_path)?;
    let mut next = current;
    next.analog_out_0_1_pad = enabled;

    SPro40Protocol::update_extension_partial_params(
        transport.request(),
        transport.node(),
        &sections,
        &caps,
        &next,
        &mut current,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to update Saffire PRO 40 output pad: {error}"))?;

    Ok(current.analog_out_0_1_pad)
}

fn read_settings(
    node_path: &str,
) -> Result<(DiceTransport, ExtensionSections, ExtensionCaps, SaffireproIoParams), String> {
    let device = discovery::device_info_for_path(node_path)?;
    if device.vendor_id != Some(FOCUSRITE_VENDOR_ID)
        || !device.model_id.is_some_and(|model| SAFFIRE_PRO_40_MODELS.contains(&model))
    {
        return Err("Saffire PRO 40 settings are unavailable for this device".to_owned());
    }

    let transport = DiceTransport::open(node_path)?;
    if let Some(expected_guid) = &device.guid {
        let rom = transport
            .node()
            .config_rom()
            .map_err(|error| format!("Failed to verify Saffire PRO 40 identity: {error}"))?;
        if discovery::parse_guid(rom).as_ref() != Some(expected_guid) {
            return Err("Saffire PRO 40 device identity changed; reconnect to the device".to_owned());
        }
    }

    let mut sections = ExtensionSections::default();
    SPro40Protocol::read_extension_sections(
        transport.request(),
        transport.node(),
        &mut sections,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to read Saffire PRO 40 extension sections: {error}"))?;

    let mut caps = ExtensionCaps::default();
    SPro40Protocol::read_extension_caps(
        transport.request(),
        transport.node(),
        &sections,
        &mut caps,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to read Saffire PRO 40 capabilities: {error}"))?;

    let mut params = SaffireproIoParams::default();
    SPro40Protocol::cache_extension_whole_params(
        transport.request(),
        transport.node(),
        &sections,
        &caps,
        &mut params,
        TIMEOUT_MS,
    )
    .map_err(|error| format!("Failed to read Saffire PRO 40 settings: {error}"))?;

    Ok((transport, sections, caps, params))
}

fn to_settings(params: &SaffireproIoParams) -> SaffirePro40Settings {
    SaffirePro40Settings {
        analog_output_1_2_pad: params.analog_out_0_1_pad,
        optical_output_mode: match params.opt_out_iface_mode {
            OpticalOutIfaceMode::Adat => "adat",
            OpticalOutIfaceMode::Spdif => "spdif",
            OpticalOutIfaceMode::AesEbu => "aes_ebu",
        }
        .to_owned(),
    }
}

fn parse_optical_output_mode(value: &str) -> Result<OpticalOutIfaceMode, String> {
    match value {
        "adat" => Ok(OpticalOutIfaceMode::Adat),
        "spdif" => Ok(OpticalOutIfaceMode::Spdif),
        _ => Err(format!("Unsupported Saffire PRO 40 optical output mode '{value}'")),
    }
}