use std::os::windows::ffi::OsStrExt;

#[link(name = "python311", kind = "raw-dylib")]
extern "C" {
    fn Py_Main(argc: i32, argv: *mut *mut u16) -> i32;
}

fn main() {
    let mut args: Vec<Vec<u16>> = std::env::args_os()
        .map(|arg| arg.encode_wide().chain(std::iter::once(0)).collect())
        .collect();
    let mut pointers: Vec<_> = args.iter_mut().map(|arg| arg.as_mut_ptr()).collect();
    let count = pointers.len() as i32;
    pointers.push(std::ptr::null_mut());
    // CPython receives Windows wide arguments. The process manifest also gives
    // native inference libraries UTF-8 paths when they call the narrow CRT API.
    let status = unsafe { Py_Main(count, pointers.as_mut_ptr()) };
    std::process::exit(status);
}
