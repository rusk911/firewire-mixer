use firewire_fireface_protocols::{
    former::{
        ff400::Ff400Protocol, ff800::Ff800Protocol, FormerMeterState,
        RmeFfFormerMeterSpecification, RmeFfFormerSpecification,
    },
    latter::{
        ff802::Ff802Protocol, ucx::FfUcxProtocol, FfLatterMeterState,
        RmeFfLatterMeterSpecification, RmeFfLatterSpecification,
    },
    RmeFfCacheableParamsOperation,
};
use hinawa::{FwNode, FwReq};

pub mod session;
pub mod clock;

pub struct Driver;

impl super::DeviceFamilyDriver for Driver {
    fn family(&self) -> super::DeviceFamily { super::DeviceFamily::Fireface }
    fn supports(&self, device: &crate::transport::discovery::DeviceInfo) -> bool {
        device.supported && device.protocol.as_deref() == Some("Fireface")
    }
}

const TIMEOUT_MS: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Ff400,
    Ff800,
    Ucx,
    Ff802,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
pub struct Ports {
    pub sources: Vec<String>,
    pub destinations: Vec<String>,
}

#[derive(Debug, serde::Serialize, PartialEq)]
pub struct MeterLevels {
    pub sources: Vec<Option<f32>>,
    pub destinations: Vec<Option<f32>>,
}

impl Model {
    pub fn from_ids(vendor: u32, model: u32) -> Option<Self> {
        if vendor != 0x000a35 {
            return None;
        }
        match model {
            1 => Some(Self::Ff800),
            2 => Some(Self::Ff400),
            4 => Some(Self::Ucx),
            5 => Some(Self::Ff802),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ff400 => "RME Fireface 400",
            Self::Ff800 => "RME Fireface 800",
            Self::Ucx => "RME Fireface UCX",
            Self::Ff802 => "RME Fireface 802",
        }
    }

    pub fn ports(self) -> Ports {
        match self {
            Self::Ff400 => former_ports::<Ff400Protocol>(),
            Self::Ff800 => former_ports::<Ff800Protocol>(),
            Self::Ucx => latter_ports::<FfUcxProtocol>(),
            Self::Ff802 => latter_ports::<Ff802Protocol>(),
        }
    }

    pub fn read_meters(self, req: &mut FwReq, node: &mut FwNode) -> Result<MeterLevels, String> {
        match self {
            Self::Ff400 => read_former_meters::<Ff400Protocol>(req, node),
            Self::Ff800 => read_former_meters::<Ff800Protocol>(req, node),
            Self::Ucx => read_latter_meters::<FfUcxProtocol>(req, node),
            Self::Ff802 => read_latter_meters::<Ff802Protocol>(req, node),
        }
    }
}

fn peak_db(level: i32, maximum: i32) -> Option<f32> {
    (level > 0).then(|| 20.0 * ((level.min(maximum) as f32) / maximum as f32).log10())
}

fn former_meter_levels(state: &FormerMeterState) -> MeterLevels {
    const MAXIMUM: i32 = 0x7fffff00;
    MeterLevels {
        sources: state.analog_inputs.iter().chain(&state.spdif_inputs).chain(&state.adat_inputs)
            .chain(&state.stream_inputs).map(|&level| peak_db(level, MAXIMUM)).collect(),
        destinations: state.analog_outputs.iter().chain(&state.spdif_outputs).chain(&state.adat_outputs)
            .map(|&level| peak_db(level, MAXIMUM)).collect(),
    }
}

fn read_former_meters<T>(req: &mut FwReq, node: &mut FwNode) -> Result<MeterLevels, String>
where
    T: RmeFfFormerMeterSpecification + RmeFfCacheableParamsOperation<FormerMeterState>,
{
    let mut state = T::create_meter_state();
    T::cache_wholly(req, node, &mut state, TIMEOUT_MS)
        .map_err(|error| format!("Could not read Fireface meters: {error}"))?;
    Ok(former_meter_levels(&state))
}

fn latter_meter_levels(state: &FfLatterMeterState, fx_count: usize) -> MeterLevels {
    const MAXIMUM: i32 = 0x07fffff0;
    let mut sources: Vec<_> = state.line_inputs.iter().chain(&state.mic_inputs)
        .chain(&state.spdif_inputs).chain(&state.adat_inputs)
        .map(|&level| peak_db(level, MAXIMUM)).collect();
    sources.extend(std::iter::repeat_n(None, fx_count));
    sources.extend(state.stream_inputs.iter().map(|&level| peak_db(level, MAXIMUM)));
    let destinations = state.line_outputs.iter().chain(&state.hp_outputs)
        .chain(&state.spdif_outputs).chain(&state.adat_outputs)
        .map(|&level| peak_db(level, MAXIMUM)).collect();
    MeterLevels { sources, destinations }
}

fn read_latter_meters<T>(req: &mut FwReq, node: &mut FwNode) -> Result<MeterLevels, String>
where
    T: RmeFfLatterMeterSpecification + RmeFfCacheableParamsOperation<FfLatterMeterState>,
{
    let mut state = T::create_meter_state();
    T::cache_wholly(req, node, &mut state, TIMEOUT_MS)
        .map_err(|error| format!("Could not read Fireface meters: {error}"))?;
    Ok(latter_meter_levels(&state, T::FX_RETURN_COUNT))
}

fn add_ports(ports: &mut Vec<String>, name: &str, count: usize) {
    ports.extend((1..=count).map(|index| format!("{name} {index}")));
}

fn former_ports<T: RmeFfFormerSpecification>() -> Ports {
    let mut sources = Vec::new();
    add_ports(&mut sources, "Analog In", T::ANALOG_INPUT_COUNT);
    add_ports(&mut sources, "S/PDIF In", T::SPDIF_INPUT_COUNT);
    add_ports(&mut sources, "ADAT In", T::ADAT_INPUT_COUNT);
    add_ports(&mut sources, "Playback", T::STREAM_INPUT_COUNT);
    let mut destinations = Vec::new();
    add_ports(&mut destinations, "Analog Out", T::ANALOG_OUTPUT_COUNT);
    add_ports(&mut destinations, "S/PDIF Out", T::SPDIF_OUTPUT_COUNT);
    add_ports(&mut destinations, "ADAT Out", T::ADAT_OUTPUT_COUNT);
    Ports { sources, destinations }
}

fn latter_ports<T: RmeFfLatterSpecification>() -> Ports {
    let mut sources = Vec::new();
    add_ports(&mut sources, "Line In", T::LINE_INPUT_COUNT);
    add_ports(&mut sources, "Mic In", T::MIC_INPUT_COUNT);
    add_ports(&mut sources, "S/PDIF In", T::SPDIF_INPUT_COUNT);
    add_ports(&mut sources, "ADAT In", T::ADAT_INPUT_COUNT);
    add_ports(&mut sources, "FX Return", T::FX_RETURN_COUNT);
    add_ports(&mut sources, "Playback", T::STREAM_INPUT_COUNT);
    let mut destinations = Vec::new();
    add_ports(&mut destinations, "Line Out", T::LINE_OUTPUT_COUNT);
    add_ports(&mut destinations, "Phones", T::HP_OUTPUT_COUNT);
    add_ports(&mut destinations, "S/PDIF Out", T::SPDIF_OUTPUT_COUNT);
    add_ports(&mut destinations, "ADAT Out", T::ADAT_OUTPUT_COUNT);
    Ports { sources, destinations }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_follow_upstream_mixer_order_and_dimensions() {
        for (model, sources, destinations, first, last) in [
            (Model::Ff400, 36, 18, "Analog In 1", "Playback 18"),
            (Model::Ff800, 56, 28, "Analog In 1", "Playback 28"),
            (Model::Ucx, 38, 18, "Line In 1", "Playback 18"),
            (Model::Ff802, 62, 30, "Line In 1", "Playback 30"),
        ] {
            let ports = model.ports();
            assert_eq!(ports.sources.len(), sources);
            assert_eq!(ports.destinations.len(), destinations);
            assert_eq!(ports.sources.first().map(String::as_str), Some(first));
            assert_eq!(ports.sources.last().map(String::as_str), Some(last));
        }
    }

    #[test]
    fn model_identification_is_specific_to_rme_and_supported_versions() {
        assert_eq!(Model::from_ids(0x000a35, 2), Some(Model::Ff400));
        assert_eq!(Model::from_ids(0x000a35, 3), None);
        assert_eq!(Model::from_ids(0, 2), None);
    }

    #[test]
    fn meter_levels_follow_source_order_and_leave_fx_unavailable() {
        let mut state = FfUcxProtocol::create_meter_state();
        state.line_inputs[0] = 0x07fffff0;
        state.mic_inputs[0] = 0x03fffff0;
        state.stream_inputs[0] = 0x07fffff0;
        state.hp_outputs[0] = 0x07fffff0;
        let levels = latter_meter_levels(&state, FfUcxProtocol::FX_RETURN_COUNT);
        assert_eq!(levels.sources.len(), Model::Ucx.ports().sources.len());
        assert_eq!(levels.destinations.len(), Model::Ucx.ports().destinations.len());
        assert_eq!(levels.sources[0], Some(0.0));
        assert!((levels.sources[6].expect("mic") + 6.0206).abs() < 0.01);
        assert_eq!(levels.sources[18], None);
        assert_eq!(levels.sources[20], Some(0.0));
        assert_eq!(levels.destinations[6], Some(0.0));
    }

    #[test]
    fn former_meter_levels_follow_source_and_destination_order() {
        let mut state = Ff400Protocol::create_meter_state();
        state.analog_inputs[0] = 0x7fffff00;
        state.spdif_inputs[0] = 0x7fffff00;
        state.adat_inputs[0] = 0x7fffff00;
        state.stream_inputs[0] = 0x7fffff00;
        state.spdif_outputs[0] = 0x7fffff00;
        let levels = former_meter_levels(&state);
        assert_eq!(levels.sources.len(), Model::Ff400.ports().sources.len());
        assert_eq!(levels.destinations.len(), Model::Ff400.ports().destinations.len());
        for index in [0, 8, 10, 18] {
            assert_eq!(levels.sources[index], Some(0.0));
        }
        assert_eq!(levels.destinations[8], Some(0.0));
    }

    #[test]
    fn meter_mapping_matches_all_model_dimensions() {
        let ff800 = former_meter_levels(&Ff800Protocol::create_meter_state());
        let ff802 = latter_meter_levels(
            &Ff802Protocol::create_meter_state(),
            Ff802Protocol::FX_RETURN_COUNT,
        );
        assert_eq!(ff800.sources.len(), Model::Ff800.ports().sources.len());
        assert_eq!(ff800.destinations.len(), Model::Ff800.ports().destinations.len());
        assert_eq!(ff802.sources.len(), Model::Ff802.ports().sources.len());
        assert_eq!(ff802.destinations.len(), Model::Ff802.ports().destinations.len());
    }
}
