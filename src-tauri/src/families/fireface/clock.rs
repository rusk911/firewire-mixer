use std::fs;
use std::path::Path;

use firewire_fireface_protocols::{
    former::{
        ff400::{Ff400ClkSrc, Ff400Config, Ff400Protocol, Ff400Status},
        ff800::{Ff800ClkSrc, Ff800Config, Ff800Protocol, Ff800Status},
    },
    latter::{
        ff802::{Ff802ClkSrc, Ff802Config, Ff802Protocol, Ff802Status},
        ucx::{FfUcxClkSrc, FfUcxConfig, FfUcxProtocol, FfUcxStatus},
    },
    ClkNominalRate, RmeFfCacheableParamsOperation, RmeFfWhollyUpdatableParamsOperation,
};
use hinawa::{FwNode, FwReq};
use serde::Serialize;

use super::{Model, TIMEOUT_MS};

#[derive(Serialize)]
pub struct ClockStatus {
    pub sample_rate: Option<u32>,
    pub active_source: &'static str,
    pub configured_source: Option<&'static str>,
    pub sources: Vec<&'static str>,
    pub stream_active: Option<bool>,
}

fn rate(rate: ClkNominalRate) -> u32 {
    match rate {
        ClkNominalRate::R32000 => 32000, ClkNominalRate::R44100 => 44100,
        ClkNominalRate::R48000 => 48000, ClkNominalRate::R64000 => 64000,
        ClkNominalRate::R88200 => 88200, ClkNominalRate::R96000 => 96000,
        ClkNominalRate::R128000 => 128000, ClkNominalRate::R176400 => 176400,
        ClkNominalRate::R192000 => 192000,
    }
}

fn ff400_source(source: Ff400ClkSrc) -> &'static str {
    match source {
        Ff400ClkSrc::Internal => "Internal", Ff400ClkSrc::WordClock => "Word Clock",
        Ff400ClkSrc::Adat => "ADAT", Ff400ClkSrc::Spdif => "S/PDIF", Ff400ClkSrc::Ltc => "LTC",
    }
}
fn ff800_source(source: Ff800ClkSrc) -> &'static str {
    match source {
        Ff800ClkSrc::Internal => "Internal", Ff800ClkSrc::WordClock => "Word Clock",
        Ff800ClkSrc::AdatA => "ADAT A", Ff800ClkSrc::AdatB => "ADAT B",
        Ff800ClkSrc::Spdif => "S/PDIF", Ff800ClkSrc::Tco => "TCO",
    }
}
fn ucx_source(source: FfUcxClkSrc) -> &'static str {
    match source {
        FfUcxClkSrc::Internal => "Internal", FfUcxClkSrc::WordClk => "Word Clock",
        FfUcxClkSrc::Coax => "Coaxial", FfUcxClkSrc::Opt => "Optical",
    }
}
fn ff802_source(source: Ff802ClkSrc) -> &'static str {
    match source {
        Ff802ClkSrc::Internal => "Internal", Ff802ClkSrc::WordClk => "Word Clock",
        Ff802ClkSrc::AdatA => "ADAT A", Ff802ClkSrc::AdatB => "ADAT B",
        Ff802ClkSrc::AesEbu => "AES/EBU",
    }
}

fn cache<T, S: Default>(req: &mut FwReq, node: &mut FwNode) -> Result<S, String>
where T: RmeFfCacheableParamsOperation<S> {
    let mut status = S::default();
    T::cache_wholly(req, node, &mut status, TIMEOUT_MS)
        .map_err(|error| format!("Could not read Fireface clock status: {error}"))?;
    Ok(status)
}

pub fn read(model: Model, req: &mut FwReq, node: &mut FwNode, node_path: &str) -> Result<ClockStatus, String> {
    let (sample_rate, active_source, configured_source, sources) = match model {
        Model::Ff400 => {
            let s: Ff400Status = cache::<Ff400Protocol, _>(req, node)?;
            let active_rate = match s.active_clk_src {
                Ff400ClkSrc::Internal => Some(s.configured_clk_rate),
                Ff400ClkSrc::Spdif => s.spdif_rate,
                _ => s.external_clk_rate,
            };
            (active_rate.map(rate), ff400_source(s.active_clk_src), Some(ff400_source(s.configured_clk_src)),
                vec!["Internal", "Word Clock", "ADAT", "S/PDIF", "LTC"])
        }
        Model::Ff800 => {
            let s: Ff800Status = cache::<Ff800Protocol, _>(req, node)?;
            let active_rate = match s.active_clk_src {
                Ff800ClkSrc::Internal => Some(s.configured_clk_rate),
                Ff800ClkSrc::Spdif => s.spdif_rate,
                _ => s.external_clk_rate,
            };
            (active_rate.map(rate), ff800_source(s.active_clk_src), Some(ff800_source(s.configured_clk_src)),
                vec!["Internal", "Word Clock", "ADAT A", "ADAT B", "S/PDIF", "TCO"])
        }
        Model::Ucx => {
            let s: FfUcxStatus = cache::<FfUcxProtocol, _>(req, node)?;
            (Some(rate(s.active_clk_rate)), ucx_source(s.active_clk_src), None,
                vec!["Internal", "Word Clock", "Coaxial", "Optical"])
        }
        Model::Ff802 => {
            let s: Ff802Status = cache::<Ff802Protocol, _>(req, node)?;
            (Some(rate(s.active_clk_rate)), ff802_source(s.active_clk_src), None,
                vec!["Internal", "Word Clock", "ADAT A", "ADAT B", "AES/EBU"])
        }
    };
    Ok(ClockStatus { sample_rate, active_source, configured_source, sources, stream_active: streaming(node_path).map(|s| s.0) })
}

pub fn set_source(model: Model, req: &mut FwReq, node: &mut FwNode, node_path: &str, source: &str) -> Result<(), String> {
    match streaming(node_path) {
        Some((_, false)) => {}
        Some(_) => return Err("Stop audio streams and close the ALSA device before changing the clock source".to_owned()),
        None => return Err("Cannot verify streaming status; clock source was not changed".to_owned()),
    }
    let result = match model {
        Model::Ff400 => {
            let source = match source {
                "Internal" => Ff400ClkSrc::Internal, "Word Clock" => Ff400ClkSrc::WordClock,
                "ADAT" => Ff400ClkSrc::Adat, "S/PDIF" => Ff400ClkSrc::Spdif,
                "LTC" => Ff400ClkSrc::Ltc, _ => return Err("Unsupported clock source".to_owned()),
            };
            let status = cache::<Ff400Protocol, Ff400Status>(req, node)?;
            let mut config = Ff400Config::default();
            config.init(&status);
            config.clk.primary_src = source;
            Ff400Protocol::update_wholly(req, node, &config, TIMEOUT_MS)
        }
        Model::Ff800 => {
            let source = match source {
                "Internal" => Ff800ClkSrc::Internal, "Word Clock" => Ff800ClkSrc::WordClock,
                "ADAT A" => Ff800ClkSrc::AdatA, "ADAT B" => Ff800ClkSrc::AdatB,
                "S/PDIF" => Ff800ClkSrc::Spdif, "TCO" => Ff800ClkSrc::Tco,
                _ => return Err("Unsupported clock source".to_owned()),
            };
            let status = cache::<Ff800Protocol, Ff800Status>(req, node)?;
            let mut config = Ff800Config::default();
            config.init(&status);
            config.clk.primary_src = source;
            Ff800Protocol::update_wholly(req, node, &config, TIMEOUT_MS)
        }
        Model::Ucx => {
            let source = match source {
                "Internal" => FfUcxClkSrc::Internal, "Word Clock" => FfUcxClkSrc::WordClk,
                "Coaxial" => FfUcxClkSrc::Coax, "Optical" => FfUcxClkSrc::Opt,
                _ => return Err("Unsupported clock source".to_owned()),
            };
            let mut config = FfUcxConfig::default();
            config.clk_src = source;
            FfUcxProtocol::update_wholly(req, node, &config, TIMEOUT_MS)
        }
        Model::Ff802 => {
            let source = match source {
                "Internal" => Ff802ClkSrc::Internal, "Word Clock" => Ff802ClkSrc::WordClk,
                "ADAT A" => Ff802ClkSrc::AdatA, "ADAT B" => Ff802ClkSrc::AdatB,
                "AES/EBU" => Ff802ClkSrc::AesEbu, _ => return Err("Unsupported clock source".to_owned()),
            };
            let mut config = Ff802Config::default();
            config.clk_src = source;
            Ff802Protocol::update_wholly(req, node, &config, TIMEOUT_MS)
        }
    };
    result.map_err(|error| format!("Could not set Fireface clock source: {error}; device configuration may be partially updated"))
}

fn parse_pcm_status(text: &str) -> Option<(bool, bool)> {
    let text = text.trim();
    if text == "closed" {
        return Some((false, false));
    }
    let state = text.lines().find_map(|line| line.trim().strip_prefix("state:"))?.trim();
    Some((state == "RUNNING", true))
}

fn streaming(node_path: &str) -> Option<(bool, bool)> {
    let node = Path::new(node_path).file_name()?.to_str()?;
    let index = node.strip_prefix("fw")?;
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sound = format!("/sys/bus/firewire/devices/{node}.0/sound");
    let cards = fs::read_dir(sound).ok()?;
    let mut seen = false;
    let mut running = false;
    let mut in_use = false;
    for card in cards {
        let card = card.ok()?;
        let name = card.file_name().to_string_lossy().into_owned();
        let number = name.strip_prefix("card")?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) { return None; }
        for pcm in fs::read_dir(format!("/proc/asound/{name}")).ok()? {
            let pcm = pcm.ok()?;
            if !pcm.file_name().to_string_lossy().starts_with("pcm") { continue; }
            for sub in fs::read_dir(pcm.path()).ok()? {
                let sub = sub.ok()?;
                if !sub.file_name().to_string_lossy().starts_with("sub") { continue; }
                let (active, busy) = parse_pcm_status(&fs::read_to_string(sub.path().join("status")).ok()?)?;
                seen = true;
                running |= active;
                in_use |= busy;
            }
        }
    }
    seen.then_some((running, in_use))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_status_distinguishes_running_open_and_closed() {
        assert_eq!(parse_pcm_status("closed\n"), Some((false, false)));
        assert_eq!(parse_pcm_status("state: RUNNING\n"), Some((true, true)));
        assert_eq!(parse_pcm_status("state: PREPARED\n"), Some((false, true)));
        assert_eq!(parse_pcm_status("unavailable"), None);
    }
}
