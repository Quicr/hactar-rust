//! The `tasks` module is responsible for managing and running various tasks in the system.
//! It provides the necessary structures and traits to define tasks, manage their execution,
//! and track their metrics.

mod no_task;

pub mod buttons_task;
pub mod chat_mocha_task;
pub mod crypto_task;
pub mod fib_task;
pub mod keyboard_task;
pub mod metrics_task;
pub mod mgmtlink_task;
pub mod netlink_task;
pub mod random_task;
pub mod render_task;
pub mod status_task;
pub mod text_edit_task;

use crate::metrics::Metrics;
use crate::msg::Msg;
use crate::stack;
use nstd::log::warn;

#[cfg(feature = "std")]
extern crate std;

extern crate bsp;

/// Structure containing information about a task.
pub struct TaskInfo {
    /// The name of the task.
    //pub name: &'static str,
    pub name: &'static [u8; 8],
    /// The interval at which the task should run, in microseconds.
    pub run_every_us: u32,
    /// The maximum allowed execution time for the task, in microseconds.
    pub time_budget_us: u64,
    /// The most stack that the task may use, in bytes. This is for `run` and `recv` separately.
    pub mem_budget_bytes: u32,
}

const JUNK_DATA_SIZE: usize = 0x1; // must be at least 1 byte

pub struct TaskData {
    pub junk_data: [u8; JUNK_DATA_SIZE],
    pub text_edit: text_edit_task::Data,
    pub chat_mocha: chat_mocha_task::Data,
    pub render: render_task::Data,
    pub crypto: crypto_task::Data,
    pub netlink: netlink_task::Data,
    pub mgmtlink: mgmtlink_task::Data,
    pub status: status_task::Data,
    pub random: random_task::Data,
}

impl TaskData {
    /// Creates a new `TaskData` instance with an empty buffer.
    pub const fn new() -> Self {
        TaskData {
            text_edit: text_edit_task::Data::new(),
            chat_mocha: chat_mocha_task::Data::new(),
            render: render_task::Data::new(),
            crypto: crypto_task::Data::new(),
            netlink: netlink_task::Data::new(),
            mgmtlink: mgmtlink_task::Data::new(),
            status: status_task::Data::new(),
            random: random_task::Data::new(),
            junk_data: [0; JUNK_DATA_SIZE],
        }
    }
}

/// Trait that defines the behavior of a task.
pub trait Task {
    /// Method to execute the task.
    fn run(
        &self,
        sender: &mut crate::mpsc::Sender<Msg>,
        bsp: &mut bsp::BSP,
        data: &mut TaskData,
        metrics: &mut Metrics,
    );

    /// Returns the task information.
    fn info(&self) -> &'static TaskInfo;
}

/// The `recv` function of a task, which handles a message from the dispatcher.
pub type RecvFn =
    fn(&Msg, &mut crate::mpsc::Sender<Msg>, &mut bsp::BSP, &mut TaskData, &mut Metrics);

/// The maximum number of tasks that can be managed by the `TaskMgr`.
pub const MAX_TASKS: usize = 12;

/// Structure that manages the execution of tasks.
pub struct TaskMgr<'a> {
    /// An array of tasks to be managed.
    tasks: [&'a dyn Task; MAX_TASKS],
    /// An array of timestamps indicating the last run time of each task.
    last_run: [hal::timer::MicroSeconds; MAX_TASKS],
    /// The number of tasks currently managed.
    num_tasks: usize,
    /// A message sender for inter-task communication.
    pub sender: &'a mut crate::mpsc::Sender<Msg>,
    /// A reference to the Board Support Package (BSP).
    pub bsp: &'a mut bsp::BSP,
    // hold all the data for the task to use
    pub data: &'a mut TaskData,
    /// A reference to the metrics structure for tracking task performance.
    pub metrics: &'a mut Metrics,
}

/// A placeholder task used when no task is assigned.
const NO_TASK: no_task::NoTask = no_task::NoTask {};

impl<'a> TaskMgr<'a> {
    /// Creates a new `TaskMgr` instance.
    pub fn new(
        s: &'a mut crate::mpsc::Sender<Msg>,
        bsp: &'a mut bsp::BSP,
        data: &'a mut TaskData,
        metrics: &'a mut Metrics,
    ) -> TaskMgr<'a> {
        TaskMgr {
            tasks: [&NO_TASK; MAX_TASKS],
            last_run: [hal::timer::MicroSeconds(0); MAX_TASKS],
            num_tasks: 0,
            sender: s,
            bsp: bsp,
            data: data,
            metrics: metrics,
        }
    }

    /// Adds a task to the `TaskMgr`.
    pub fn add_task(&mut self, task: &'a dyn Task) {
        if self.num_tasks >= MAX_TASKS {
            panic!("Too many tasks");
        }
        self.tasks[self.num_tasks] = task;
        self.num_tasks += 1;
    }

    /// Runs all the tasks managed by the `TaskMgr`, ensuring
    /// they adhere to their time and memory budgets.
    /// The method also updates the task metrics.
    pub fn run(&mut self) {
        for i in 0..self.num_tasks {
            let t = self.tasks[i];
            let info = t.info();

            let now = hal::timer::current_time();

            if now.sub(self.last_run[i]).as_u64() < info.run_every_us as u64 {
                continue;
            }

            // the time includes measuring the stack
            let start_time = now;

            let top = stack::repaint();
            t.run(self.sender, self.bsp, self.data, self.metrics);
            let stack_usage = stack::used_below(top);

            let end_time = hal::timer::current_time();

            self.last_run[i] = start_time;

            let duration = end_time.sub(start_time).as_u64();
            if duration > info.time_budget_us {
                warn!(
                    "Task {} exceeded time budget: {} us, limit {} us, start {}, end {}",
                    *info.name,
                    duration,
                    info.time_budget_us,
                    start_time.as_u64(),
                    end_time.as_u64()
                );
                //TODO panic!("Task {} overran time budget", i);
            }

            if stack_usage > info.mem_budget_bytes as usize {
                warn!(
                    "Task {} exceeded memory budget: {} bytes, limit {} bytes",
                    *info.name, stack_usage, info.mem_budget_bytes
                );
                //TODO panic!("Task {} overran memory budget", i);
            }

            // Update metrics
            self.metrics.task_name[i] = *info.name;
            self.metrics.task_run_count[i] += 1;
            let max_stack = &mut self.metrics.task_max_stack[i];
            *max_stack = (*max_stack).max(stack_usage as u32);
            let max_duration = &mut self.metrics.task_max_duration_us[i];
            *max_duration = (*max_duration).max(duration as u32);
        }
    }

    /// Passes a message to the `recv` function of a task, and checks the stack that it uses against
    /// the memory budget of the task. This also updates the task metrics, if the task was added.
    ///
    /// This is not inlined, so that `recv` can not be inlined in the caller, which would hide its
    /// stack from the measurement.
    #[inline(never)]
    pub fn recv(&mut self, task: &dyn Task, recv: RecvFn, msg: &Msg) {
        let top = stack::repaint();
        recv(msg, self.sender, self.bsp, self.data, self.metrics);
        let stack_usage = stack::used_below(top);

        let info = task.info();
        if stack_usage > info.mem_budget_bytes as usize {
            warn!(
                "Task {} exceeded memory budget in recv: {} bytes, limit {} bytes",
                *info.name, stack_usage, info.mem_budget_bytes
            );
        }

        let tasks = &self.tasks[..self.num_tasks];
        if let Some(i) = tasks.iter().position(|t| t.info().name == info.name) {
            let max_stack = &mut self.metrics.task_max_recv_stack[i];
            *max_stack = (*max_stack).max(stack_usage as u32);
        }
    }
}
