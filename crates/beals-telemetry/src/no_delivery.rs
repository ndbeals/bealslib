//! What the pipeline asks of delivery, in a build without that feature: there is no spool, and nothing
//! is sent.

use std::io;

use opentelemetry::KeyValue;
use opentelemetry::metrics::Meter;

use crate::options::Options;

pub(crate) struct Plan;

impl Plan {
    pub(crate) fn of(_: &Options, _off: bool) -> Plan {
        Plan
    }

    pub(crate) fn sends(&self) -> bool {
        false
    }

    pub(crate) fn carry_out(self) -> Option<Sending> {
        None
    }
}

/// There is never one, nor a `SpoolSink`.
pub(crate) enum Sending {}

impl Sending {
    pub(crate) fn install_id(&self) -> Option<KeyValue> {
        match *self {}
    }

    pub(crate) fn sink(&self, _: &str) -> Option<SpoolSink> {
        match *self {}
    }

    pub(crate) fn start(self, _: &Meter) {
        match self {}
    }
}

pub(crate) enum SpoolSink {}

impl SpoolSink {
    pub(crate) fn put(&mut self, _: &[u8]) -> io::Result<()> {
        match *self {}
    }
}

/// Never called: only a run that sends has something to warn about.
pub(crate) fn warn(_: &str) {}
