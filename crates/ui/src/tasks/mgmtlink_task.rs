use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use bsp::mgmtlink::MgmtLinkMessage;
use hal::uart;
use nstd::debug;

/// Structure representing the MgmtLink task.
pub struct MgmtLinkTask {}

/// Received bytes are left in the UART until there are at least this many.
const MIN_READ_BYTES: usize = 10;

/// The most bytes read from the UART in one run.
const MAX_READ_BYTES: usize = 30;

pub struct Data {
    /// Bytes read from the UART. Statically allocated as part of `TaskData`.
    rx_buf: [u8; MAX_READ_BYTES],
}

impl Data {
    /// Creates a new `Data` instance with an empty buffer.
    pub const fn new() -> Self {
        Data {
            rx_buf: [0; MAX_READ_BYTES],
        }
    }
}

/// Information about the MgmtLink task.
const MGMTLINK_TASK_INFO: TaskInfo = TaskInfo {
    name: b"MgmtLink",
    run_every_us: 100_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 500,
};

pub fn recv(
    msg: &Msg,
    _sender: &mut crate::mpsc::Sender<Msg>,
    bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    let _data = &mut task_data.mgmtlink;

    match msg {
        Msg::MgmtPing => {
            bsp.mgmtlink.send(MgmtLinkMessage::OutPong);
        }
        _ => {}
    }
}

impl Task for MgmtLinkTask {
    /// Method to execute the MgmtLink task.
    /// Checks for a message from the MGMT CPU and passes it on to the other tasks.
    fn run(
        &self,
        sender: &mut crate::mpsc::Sender<Msg>,
        bsp: &mut bsp::BSP,
        task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
        match bsp.mgmtlink.receive() {
            MgmtLinkMessage::InPing => sender.send(Msg::MgmtPing),
            MgmtLinkMessage::InBatteryLevel { percent } => {
                sender.send(Msg::BatteryLevel { percent })
            }
            MgmtLinkMessage::InUsbConnected { connected } => {
                sender.send(Msg::UsbConnected(connected))
            }
            MgmtLinkMessage::None | MgmtLinkMessage::OutPong => {}
        }

        let available = uart::available1();
        if available >= MIN_READ_BYTES {
            let len = available.min(MAX_READ_BYTES);
            let received = &mut task_data.mgmtlink.rx_buf[..len];
            for byte in received.iter_mut() {
                *byte = uart::read1();
            }
            debug!("MgmtLink received {} bytes: {}", len, &received[..]);
        }
    }

    /// Returns the information about the MgmtLink task.
    fn info(&self) -> &'static TaskInfo {
        &MGMTLINK_TASK_INFO
    }
}
