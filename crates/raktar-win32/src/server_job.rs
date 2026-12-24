use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const CREATE_FAILED: &str = "could not create the server job object";
const LIMIT_FAILED: &str = "could not set the server job object limit";
const ASSIGN_FAILED: &str = "could not assign the server to its job object";

/// Puts the server process into a job object that ends its processes when the server dies.
///
/// The job handle stays open for the whole process life on purpose.
/// The system closes the last handle when the server dies, and then ends every process in the job.
#[allow(unsafe_code)]
pub fn begin_server_job() -> Result<(), &'static str> {
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: The job handle is owned and stays open on purpose until the server dies.
    // The GetCurrentProcess pseudo handle is not owned and needs no close.
    // The job calls receive null optional inputs and the valid handles named here.
    unsafe {
        let job: HANDLE = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(CREATE_FAILED);
        }
        let length = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        let information =
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast::<std::ffi::c_void>();
        let set =
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, information, length);
        if set == 0 {
            let _ = CloseHandle(job);
            return Err(LIMIT_FAILED);
        }
        let process = GetCurrentProcess();
        if AssignProcessToJobObject(job, process) == 0 {
            let _ = CloseHandle(job);
            return Err(ASSIGN_FAILED);
        }
    }
    Ok(())
}
