use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use nstd::vec::Vec;

/// Structure representing the NetLink task.
pub struct NetLinkTask {}

/// Tags of the TLVs from NET. These are not used until receiving is implemented.
#[allow(dead_code)]
const TAG_AUDIO_FRAME: u16 = 113; // variable length
#[allow(dead_code)]
const TAG_WIFI_STATUS: u16 = 114; // 1 byte
#[allow(dead_code)]
const TAG_MOQ_STATUS: u16 = 115; // 1 byte

pub struct Data {
    _junk: u32,
}

impl Data {
    /// Creates a new `Data` instance with an empty buffer.
    pub const fn new() -> Self {
        Data { _junk: 0 }
    }
}

/// Information about the NetLink task.
const NETLINK_TASK_INFO: TaskInfo = TaskInfo {
    name: b"NetLink_",
    run_every_us: 100_000,
    time_budget_us: 10_000,
    mem_budget_bytes: 500,
};

pub fn recv(
    msg: &Msg,
    sender: &mut crate::mpsc::Sender<Msg>,
    _bsp: &mut bsp::BSP,
    task_data: &mut TaskData,
    _metrics: &mut Metrics,
) {
    let _data = &mut task_data.netlink;

    match msg {
        Msg::EncTxtMsgOut {
            object_id,
            group_id,
            track_alias,
            key_id,
            enc_text,
            auth_tag,
        } => {
            let _ = enc_text;

            // Just echo the message back

            let mut txt = Vec::<u8, 160>::new(0);
            txt.push(b'H');
            txt.push(b'i');

            let msg = Msg::EncTxtMsgIn {
                object_id: *object_id,
                group_id: *group_id,
                track_alias: *track_alias,
                key_id: *key_id,
                enc_text: txt,
                auth_tag: *auth_tag,
            };
            sender.send(msg);
        }
        _ => {}
    }
}

impl Task for NetLinkTask {
    /// Method to execute the NetLink task.
    /// Reads the state of the NetLink and sends a message if the state has changed.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        _task_data: &mut TaskData,
        _metrics: &mut Metrics,
    ) {
    }

    /// Returns the information about the NetLink task.
    fn info(&self) -> &'static TaskInfo {
        &NETLINK_TASK_INFO
    }
}
