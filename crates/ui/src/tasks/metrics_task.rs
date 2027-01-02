//! The `metrics_task` module contains the implementation of the metrics task.
//! This task is responsible for periodically printing all metrics to the console
//! and then resetting the metrics.

use super::{Task, TaskData};
use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::tasks::TaskInfo;

use crate::tasks::MAX_TASKS;
use nstd::log::info;

/// Structure representing the metrics task.
pub struct MetricsTask {}

/// Information about the metrics task.
const METRICS_TASK_INFO: TaskInfo = TaskInfo {
    name: b"Metrics_",
    run_every_us: 30_000_000,
    time_budget_us: 2_000_000,
    mem_budget_bytes: 750,
};

impl Task for MetricsTask {
    /// Method to execute the metrics task.
    /// Prints and resets the metrics of all tasks.
    ///
    /// Prints the number of runs, maximum stack usage of `run` and `recv`, and maximum duration
    /// of `run` for each task.
    /// Then resets the metrics for all tasks.
    fn run(
        &self,
        _sender: &mut crate::mpsc::Sender<Msg>,
        _bsp: &mut bsp::BSP,
        _task_data: &mut TaskData,
        metrics: &mut Metrics,
    ) {
        info!("Metrics:");

        for i in 0..MAX_TASKS {
            if metrics.task_run_count[i] == 0 {
                continue;
            }

            info!(
                "Task {}: {:4} runs, {:5} bytes run, {:5} bytes recv, {:7} uS",
                metrics.task_name[i],
                metrics.task_run_count[i],
                metrics.task_max_stack[i],
                metrics.task_max_recv_stack[i],
                metrics.task_max_duration_us[i]
            );

            if true {
                metrics.task_run_count[i] = 0;
                metrics.task_max_stack[i] = 0;
                metrics.task_max_recv_stack[i] = 0;
                metrics.task_max_duration_us[i] = 0;
            }
        }
    }

    /// Returns the information about the metrics task.
    #[allow(dead_code)]
    fn info(&self) -> &'static TaskInfo {
        &METRICS_TASK_INFO
    }
}
