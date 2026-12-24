use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;
use bsp::mgmtlink::MgmtLinkMessage;
use hal::uart;
use nstd::{debug, error};

/// Structure representing the MgmtLink task.
pub struct MgmtLinkTask {}

/// Every TLV from MGMT starts with this.
const SYNC_WORD: [u8; 4] = *b"LINK";

/// The max size od data in a TLV from MGMT
const MAX_RX_DATA: usize = 16;

pub struct Data {
    /// Bytes read from the UART. Statically allocated as part of `TaskData`.
    rx_sync: [u8; 4], //
    rx_tag: [u8;2],
    rx_len: [u8;4],
    have_heder: bool,
    rx_data: [u8;  MAX_RX_DATA],
}

impl Data {
    /// Creates a new `Data` instance with an empty buffer.
    pub const fn new() -> Self {
        Data {
            rx_sync: [0; 4],
            rx_tag: [0; 2],
            rx_len: [0; 4],
            have_heder: false,
            rx_data: [0;  MAX_RX_DATA],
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
        // read any messages from the MGMT CPU
        let available = uart::available1();
        if ( available >= 10 ) && ( task_data.mgmtlink.have_heder == false ) {
            // read 4 bytes in sync
            let received = &mut task_data.mgmtlink.rx_sync;
            for byte in received.iter_mut() {
                *byte = uart::read1();
            }
            debug!("MgmtLink received sync {}", task_data.mgmtlink.rx_sync );

            if task_data.mgmtlink.rx_sync != SYNC_WORD {
                // Lost our place in the stream, so drop everything received so
                // far and look for a header again in the next bytes to arrive.
                error!("MgmtLink bad sync word, flushing receive buffer");
                uart::flush_rx1();
            } else {
                // read 2 bytes into tag
                let received = &mut task_data.mgmtlink.rx_tag;
                for byte in received.iter_mut() {
                    *byte = uart::read1();
                }

                // read 4 bytes into len
                let received = &mut task_data.mgmtlink.rx_len;
                for byte in received.iter_mut() {
                    *byte = uart::read1();
                }

                let tag: u16 = u16::from_be_bytes(task_data.mgmtlink.rx_tag);
                let len: u32 = u32::from_be_bytes(task_data.mgmtlink.rx_len);

                debug!("MgmtLink received Tag {} len={}", tag, len );
                if len as usize > MAX_RX_DATA {
                    // The value would not fit in rx_data
                    error!("MgmtLink length {} too long, flushing receive buffer", len);
                    uart::flush_rx1();
                } else {
                    task_data.mgmtlink.have_heder = true;
                }
            }
        }

        if task_data.mgmtlink.have_heder {
            let len: u32 = u32::from_be_bytes(task_data.mgmtlink.rx_len);
            let available = uart::available1();
            if  available >= len  as usize {
                let received = &mut task_data.mgmtlink.rx_data[0..len as usize];
                for byte in received.iter_mut() {
                    *byte = uart::read1();
                }

                debug!("MgmtLink received value of size {}", len );
                task_data.mgmtlink.have_heder = false;

                // TODO - process the received data
            }
        }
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
