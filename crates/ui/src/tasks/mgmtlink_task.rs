use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use bsp::mgmtlink::MgmtLinkMessage;

/// Structure representing the MgmtLink task.
pub struct MgmtLinkTask {}

pub struct Data {
    _junk: u32,
}

impl Data {
    /// Creates a new `Data` instance with an empty buffer.
    pub const fn new() -> Self {
        Data { _junk: 0 }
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
        _task_data: &mut TaskData,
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
    }

    /// Returns the information about the MgmtLink task.
    fn info(&self) -> &'static TaskInfo {
        &MGMTLINK_TASK_INFO
    }
}
