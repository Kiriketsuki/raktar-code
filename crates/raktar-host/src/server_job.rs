//! The job object that holds the server process on Windows.

use std::ffi::c_void;

const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;

type Handle = *mut c_void;
type Bool = i32;

#[repr(C)]
#[derive(Default)]
struct BasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    read_operation_count: u64,
    write_operation_count: u64,
    other_operation_count: u64,
    read_transfer_count: u64,
    write_transfer_count: u64,
    other_transfer_count: u64,
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimitInformation {
    basic_limit_information: BasicLimitInformation,
    io_info: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[link(name = "kernel32")]
#[allow(unsafe_code)]
unsafe extern "system" {
    #[link_name = "CreateJobObjectW"]
    fn create_job_object_w(attributes: *const c_void, name: *const u16) -> Handle;
    #[link_name = "SetInformationJobObject"]
    fn set_information_job_object(
        job: Handle,
        info_class: i32,
        information: *const c_void,
        length: u32,
    ) -> Bool;
    #[link_name = "AssignProcessToJobObject"]
    fn assign_process_to_job_object(job: Handle, process: Handle) -> Bool;
    #[link_name = "GetCurrentProcess"]
    fn get_current_process() -> Handle;
    #[link_name = "CloseHandle"]
    fn close_handle(handle: Handle) -> Bool;
}

/// Keeps the server job open for the life of the process.
pub struct ServerJob {
    _handle: usize,
}

/// A reason why the server could not enter its job object.
pub struct ServerJobError {
    message: &'static str,
}

impl ServerJobError {
    pub fn message(&self) -> &'static str {
        self.message
    }
}

#[allow(unsafe_code)]
pub fn begin_server_job() -> Result<ServerJob, ServerJobError> {
    // The Win32 job calls follow make_job_object in process-wrap.
    // The server keeps the handle open until it dies, so the system ends every child in the job.
    unsafe {
        let job = create_job_object_w(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(ServerJobError {
                message: "could not create the server job object",
            });
        }
        let limits = ExtendedLimitInformation {
            basic_limit_information: BasicLimitInformation {
                limit_flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                ..BasicLimitInformation::default()
            },
            ..ExtendedLimitInformation::default()
        };
        let length = std::mem::size_of::<ExtendedLimitInformation>() as u32;
        let information = (&limits as *const ExtendedLimitInformation).cast::<c_void>();
        let set = set_information_job_object(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
            information,
            length,
        );
        if set == 0 {
            let _ = close_handle(job);
            return Err(ServerJobError {
                message: "could not set the server job object limit",
            });
        }
        if assign_process_to_job_object(job, get_current_process()) == 0 {
            let _ = close_handle(job);
            return Err(ServerJobError {
                message: "could not assign the server to its job object",
            });
        }
        Ok(ServerJob {
            _handle: job as usize,
        })
    }
}
