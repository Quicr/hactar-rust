//!
//! This module is responsible for processing all the incoming messages
//! from tasks and dispatching them to the appropriate task for handling.
//!

extern crate bsp;

#[cfg(feature = "std")]
extern crate std;

use crate::channel::mpsc;
use crate::{msg, tasks};
use nstd::log::info;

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
                info!("  PTT button dispatched");
            }
            msg::Msg::Keyboard { key } => {
                info!("  Keyboard key press: {} dispatched", key as u32);

                tasks::text_edit_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::TextInput { .. } => {
                info!("  TextInput dispatched");

                tasks::chat_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::TxtMsgOut { .. } => {
                info!("  TxtMsgOut dispatched");

                tasks::crypto_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::EncTxtMsgOut { .. } => {
                info!("  EncTxtMsgOut dispatched");

                tasks::link_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintMsg { .. } => {
                info!("  PrintMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintClearInputMsg { .. } => {
                info!("  PrintClearInputMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintInputMsg { .. } => {
                info!("  PrintInputMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::PrintClearMsg => {
                info!("  PrintClearMsg dispatched");

                tasks::render_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::EncTxtMsgIn { .. } => {
                info!("  EncTxtMsgIn dispatched");

                tasks::crypto_task::recv(
                    &msg,
                    &mut task_mgr.sender,
                    &mut task_mgr.bsp,
                    &mut task_mgr.data,
                    &mut task_mgr.metrics,
                );
            }
            msg::Msg::TxtMsgIn { .. } => {
                info!("  TxtMsgIn dispatched");

                tasks::chat_task::recv(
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
