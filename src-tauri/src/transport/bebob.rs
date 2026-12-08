use std::thread::{self, JoinHandle};

use firewire_bebob_protocols::BebobAvc;
use glib::{MainContext, MainLoop, Source};
use hinawa::prelude::FwNodeExt;
use hinawa::{FwNode, FwReq};

use super::dice::stop_dispatcher;

pub struct BebobTransport {
    node: FwNode,
    _avc: BebobAvc,
    req: FwReq,
    context: MainContext,
    main_loop: MainLoop,
    _source: Source,
    dispatcher: Option<JoinHandle<()>>,
}

impl BebobTransport {
    pub fn open(node_path: &str) -> Result<Self, String> {
        if !is_firewire_node_path(node_path) {
            return Err(format!("Invalid FireWire device path: {node_path}"));
        }

        let node = FwNode::new();
        node.open(node_path, 0)
            .map_err(|error| format!("Failed to open {node_path}: {error}"))?;

        let avc = BebobAvc::default();
        avc.bind(&node)
            .map_err(|error| format!("Failed to bind BeBoB FCP transport: {error}"))?;

        let context = MainContext::new();
        let source = node
            .create_source()
            .map_err(|error| format!("Failed to create FireWire event source: {error}"))?;
        source.attach(Some(&context));

        let main_loop = MainLoop::new(Some(&context), false);
        let dispatch_loop = main_loop.clone();
        let dispatcher = thread::Builder::new()
            .name("firemix-bebob-events".to_owned())
            .spawn(move || dispatch_loop.run())
            .map_err(|error| format!("Failed to start GLib event dispatcher: {error}"))?;

        Ok(Self {
            node,
            _avc: avc,
            req: FwReq::new(),
            context,
            main_loop,
            _source: source,
            dispatcher: Some(dispatcher),
        })
    }

    pub fn node(&self) -> &FwNode {
        &self.node
    }

    pub fn request(&self) -> &FwReq {
        &self.req
    }
}

impl Drop for BebobTransport {
    fn drop(&mut self) {
        stop_dispatcher(&self.context, &self.main_loop);
        if let Some(dispatcher) = self.dispatcher.take() {
            let _ = dispatcher.join();
        }
    }
}

fn is_firewire_node_path(path: &str) -> bool {
    path.strip_prefix("/dev/fw")
        .is_some_and(|node| !node.is_empty() && node.bytes().all(|byte| byte.is_ascii_digit()))
}