//!
//! This module is responsible for processing all the incoming messages
//! from tasks and dispatching them to the appropriate task for handling.
//!

extern crate bsp;

#[cfg(feature = "std")]
extern crate std;

use crate::channel::mpsc;
use crate::{msg, tasks};
use nstd::log::debug;

/// Processes all the incoming messages from tasks and dispatches them to the
/// appropriate task for handling.
///
/// Consumes all the messages from the receiver and
/// processes them each time it is called.
///
pub fn process(receiver: mpsc::Receiver<msg::Msg>, task_mgr: &mut tasks::TaskMgr) {
    let mut loop_count = 0;
    loop {
        let msg = receiver.recv();
        if msg == msg::Msg::None {
            break;
        }
        match msg {
            msg::Msg::PttButton(pressed) => {
                let _ = pressed;
                debug!("PTT button {} dispatched", pressed as u8);

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );

                tasks::random_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::AiButton(pressed) => {
                let _ = pressed;
                debug!("AI button {} dispatched", pressed as u8);

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );

                tasks::random_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::VolUpButton(pressed) => {
                let _ = pressed;
                debug!("Volume up button {} dispatched", pressed as u8);

                tasks::random_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::VolDownButton(pressed) => {
                let _ = pressed;
                debug!("Volume down button {} dispatched", pressed as u8);

                tasks::random_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::Keyboard { key } => {
                debug!("Keyboard key press: {} dispatched", key as u8);

                tasks::text_edit_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );

                tasks::random_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::TextInput { .. } => {
                debug!("TextInput dispatched");

                tasks::chat_mocha_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::TxtMsgOut { .. } => {
                debug!("TxtMsgOut dispatched");

                tasks::crypto_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::EncTxtMsgOut { .. } => {
                debug!("EncTxtMsgOut dispatched");

                tasks::netlink_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintMsg { .. } => {
                debug!("PrintMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintClearInputMsg { .. } => {
                debug!("PrintClearInputMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintInputMsg { .. } => {
                debug!("PrintInputMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintStatusMsg { .. } => {
                // not debug, as this is sent every second
                nstd::trace!("PrintStatusMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintClearMsg => {
                debug!("PrintClearMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::EncTxtMsgIn { .. } => {
                debug!("EncTxtMsgIn dispatched");

                tasks::crypto_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::TxtMsgIn { .. } => {
                debug!("TxtMsgIn dispatched");

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::MgmtPing => {
                debug!("MgmtPing dispatched");

                tasks::mgmtlink_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::BatteryLevel { percent } => {
                let _ = percent;
                debug!("Battery level {} dispatched", percent);

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::UsbConnected(connected) => {
                let _ = connected;
                debug!("USB connected {} dispatched", connected as u8);

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::WifiStatus(connected) => {
                let _ = connected;
                debug!("WifiStatus {} dispatched", connected as u8);

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::CurrentTime { unix_ms } => {
                let _ = unix_ms;
                debug!("CurrentTime {} dispatched", unix_ms);

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );

                tasks::chat_mocha_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );

                tasks::random_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::MoqRelayStatus(ready) => {
                let _ = ready;
                debug!("MoqRelayStatus {} dispatched", ready as u8);

                tasks::status_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );

                tasks::chat_mocha_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::MoqChannelStatus { channel_id, state } => {
                let _ = (channel_id, state);
                debug!(
                    "MoqChannelStatus channel {} state {} dispatched",
                    channel_id, state as u8
                );

                tasks::chat_mocha_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::MoqGotObject {
                channel_id,
                group_id,
                object_id,
            } => {
                let _ = (channel_id, group_id, object_id);
                debug!(
                    "MoqGotObject channel {} group {} object {} dispatched",
                    channel_id, group_id, object_id
                );

                tasks::chat_mocha_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::MoqObject {
                channel_id,
                group_id,
                object_id,
                payload,
            } => {
                let _ = (channel_id, group_id, object_id, payload);
                debug!(
                    "MoqObject channel {} group {} object {} length {} dispatched",
                    channel_id,
                    group_id,
                    object_id,
                    payload.len()
                );

                tasks::chat_mocha_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }

            _ => {}
        }

        loop_count += 1;
        if loop_count > 10 {
            break;
        }
    }
}
