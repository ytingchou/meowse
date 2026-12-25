// Phase3 拆分：自 src/v15.rs 機械搬移（原 mod win_ffi），行為不變。

use std::os::raw::c_void;

pub(super) type Handle = *mut c_void;
pub(crate) type Bool = i32;
pub(super) type Dword = u32;

pub(super) const CREATE_NEW_PROCESS_GROUP: Dword = 0x0000_0200;
pub(super) const CREATE_SUSPENDED: Dword = 0x0000_0004;
pub(super) const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: Dword = 0x0000_2000;
pub(super) const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
pub(super) const LOCKFILE_FAIL_IMMEDIATELY: Dword = 0x0000_0001;
pub(super) const LOCKFILE_EXCLUSIVE_LOCK: Dword = 0x0000_0002;
pub(super) const ERROR_LOCK_VIOLATION: i32 = 33;
const ERROR_INVALID_PARAMETER: i32 = 87;
pub(super) const ERROR_ACCESS_DENIED: i32 = 5;
pub(super) const PROCESS_QUERY_LIMITED_INFORMATION: Dword = 0x1000;
pub(super) const STILL_ACTIVE: Dword = 259;
pub(super) const TH32CS_SNAPTHREAD: Dword = 0x0000_0004;
pub(super) const THREAD_SUSPEND_RESUME: Dword = 0x0002;
pub(super) const FILE_SHARE_READ: u32 = 0x0000_0001;
pub(super) const FILE_SHARE_WRITE: u32 = 0x0000_0002;
pub(super) const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

#[repr(C)]
#[derive(Default)]
pub(super) struct FileTime {
    pub(crate) low: Dword,
    pub(crate) high: Dword,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct IoCounters {
    pub(crate) read_operation_count: u64,
    pub(crate) write_operation_count: u64,
    pub(crate) other_operation_count: u64,
    pub(crate) read_transfer_count: u64,
    pub(crate) write_transfer_count: u64,
    pub(crate) other_transfer_count: u64,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct JobObjectBasicLimitInformation {
    pub(crate) per_process_user_time_limit: i64,
    pub(crate) per_job_user_time_limit: i64,
    pub(crate) limit_flags: Dword,
    pub(crate) minimum_working_set_size: usize,
    pub(crate) maximum_working_set_size: usize,
    pub(crate) active_process_limit: Dword,
    pub(crate) affinity: usize,
    pub(crate) priority_class: Dword,
    pub(crate) scheduling_class: Dword,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct JobObjectExtendedLimitInformation {
    pub(crate) basic_limit_information: JobObjectBasicLimitInformation,
    pub(crate) io_info: IoCounters,
    pub(crate) process_memory_limit: usize,
    pub(crate) job_memory_limit: usize,
    pub(crate) peak_process_memory_used: usize,
    pub(crate) peak_job_memory_used: usize,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Overlapped {
    pub(crate) internal: usize,
    pub(crate) internal_high: usize,
    pub(crate) offset: Dword,
    pub(crate) offset_high: Dword,
    pub(crate) event: Handle,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct ThreadEntry32 {
    pub(crate) size: Dword,
    pub(crate) cnt_usage: Dword,
    pub(crate) thread_id: Dword,
    pub(crate) owner_process_id: Dword,
    pub(crate) base_pri: i32,
    pub(crate) delta_pri: i32,
    pub(crate) flags: Dword,
}

extern "system" {
    pub(super) fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
    pub(super) fn SetInformationJobObject(
        job: Handle,
        class: i32,
        info: *mut c_void,
        info_len: Dword,
    ) -> Bool;
    pub(super) fn AssignProcessToJobObject(job: Handle, process: Handle) -> Bool;
    pub(super) fn TerminateJobObject(job: Handle, exit_code: Dword) -> Bool;
    pub(super) fn CloseHandle(handle: Handle) -> Bool;
    pub(super) fn LockFileEx(
        file: Handle,
        flags: Dword,
        reserved: Dword,
        bytes_low: Dword,
        bytes_high: Dword,
        overlapped: *mut Overlapped,
    ) -> Bool;
    pub(super) fn UnlockFileEx(
        file: Handle,
        reserved: Dword,
        bytes_low: Dword,
        bytes_high: Dword,
        overlapped: *mut Overlapped,
    ) -> Bool;
    pub(super) fn OpenProcess(access: Dword, inherit: Bool, pid: Dword) -> Handle;
    pub(super) fn GetCurrentProcess() -> Handle;
    pub(super) fn GetProcessTimes(
        process: Handle,
        creation: *mut FileTime,
        exit: *mut FileTime,
        kernel: *mut FileTime,
        user: *mut FileTime,
    ) -> Bool;
    pub(super) fn GetExitCodeProcess(process: Handle, exit_code: *mut Dword) -> Bool;
    pub(super) fn CreateToolhelp32Snapshot(flags: Dword, pid: Dword) -> Handle;
    pub(super) fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry32) -> Bool;
    pub(super) fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry32) -> Bool;
    pub(super) fn OpenThread(access: Dword, inherit: Bool, thread_id: Dword) -> Handle;
    pub(super) fn ResumeThread(thread: Handle) -> Dword;
}
