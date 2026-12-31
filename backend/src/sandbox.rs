//! Takes away a process's own access to the system before it runs a solver, so
//! that a solver escaping from Wasmtime still can't open files, use the network,
//! start programs or touch other processes. Enforced by the kernel (seccomp) and
//! impossible to undo.

/// Lock down all threads of this process, now and in the future. Files and sockets
/// that are already open stay usable.
#[cfg(target_os = "linux")]
pub fn lock_down() -> anyhow::Result<()> {
    use std::collections::BTreeMap;

    use seccompiler::{
        apply_filter_all_threads, BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp,
        SeccompCondition, SeccompFilter, SeccompRule,
    };

    let install = |rules, otherwise, matched| -> anyhow::Result<()> {
        let arch = std::env::consts::ARCH.try_into()?;
        let program: BpfProgram =
            SeccompFilter::new(rules, otherwise, matched, arch)?.try_into()?;
        Ok(apply_filter_all_threads(&program)?)
    };

    // Filters can't inspect the arguments of clone3. If it seems missing, libc
    // starts threads with clone instead, which is restricted below.
    install(
        BTreeMap::from([(libc::SYS_clone3, vec![])]),
        SeccompAction::Allow,
        SeccompAction::Errno(libc::ENOSYS as u32),
    )?;

    // Everything Wasmtime needs to compile and run. All else fails with EPERM.
    let mut allowed: BTreeMap<i64, Vec<SeccompRule>> = [
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_writev,
        libc::SYS_close,
        libc::SYS_mmap,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_mprotect,
        libc::SYS_madvise,
        libc::SYS_brk,
        libc::SYS_membarrier,
        libc::SYS_futex,
        libc::SYS_clone3,
        libc::SYS_set_robust_list,
        libc::SYS_rseq,
        libc::SYS_gettid,
        libc::SYS_getpid,
        libc::SYS_sched_yield,
        libc::SYS_sched_getaffinity,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_restart_syscall,
        libc::SYS_clock_gettime,
        libc::SYS_clock_nanosleep,
        libc::SYS_nanosleep,
        libc::SYS_getrandom,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ]
    .into_iter()
    .map(|syscall| (syscall, vec![]))
    .collect();

    // New threads, but not new processes
    let thread = libc::CLONE_THREAD as u64;
    allowed.insert(
        libc::SYS_clone,
        vec![SeccompRule::new(vec![SeccompCondition::new(
            0,
            SeccompCmpArgLen::Qword,
            SeccompCmpOp::MaskedEq(thread),
            thread,
        )?])?],
    );
    install(
        allowed,
        SeccompAction::Errno(libc::EPERM as u32),
        SeccompAction::Allow,
    )
}

#[cfg(not(target_os = "linux"))]
pub fn lock_down() -> anyhow::Result<()> {
    anyhow::bail!("Solvers can only be locked down on Linux")
}

/// Lock down this process and verify that it worked, by trying what an escaped
/// solver might try.
#[cfg(target_os = "linux")]
pub fn check() -> anyhow::Result<()> {
    let attempts = || {
        // SAFETY: plain system calls; a forked child exits immediately
        let (forked, signalled) = unsafe {
            let forked = libc::fork();
            if forked == 0 {
                libc::_exit(0);
            }
            (forked > 0, libc::kill(libc::getpid(), 0) == 0)
        };
        [
            ("open a file", std::fs::File::open("/proc/self/exe").is_ok()),
            ("list a directory", std::fs::read_dir("/").is_ok()),
            // The runner may not have any other kind of socket to begin with
            (
                "open a socket",
                std::os::unix::net::UnixDatagram::unbound().is_ok(),
            ),
            ("start a process", forked),
            ("send a signal", signalled),
        ]
    };
    // Make sure that the attempts can succeed, or they would prove nothing
    let before = attempts();
    let can_open = || std::fs::File::open("/proc/self/exe").is_ok();
    let (locked, wait) = std::sync::mpsc::channel::<()>();
    let older_thread = std::thread::spawn(move || {
        let _ = wait.recv();
        can_open()
    });
    lock_down()?;
    for ((action, worked), (_, still_works)) in before.into_iter().zip(attempts()) {
        anyhow::ensure!(
            worked,
            "Can't check the sandbox: failed to {action} before it"
        );
        anyhow::ensure!(
            !still_works,
            "The sandbox doesn't work: could still {action}"
        );
    }
    // Threads are needed, and must be locked down too
    drop(locked);
    for thread in [older_thread, std::thread::spawn(can_open)] {
        anyhow::ensure!(
            !thread.join().unwrap_or(true),
            "A thread is not locked down"
        );
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn check() -> anyhow::Result<()> {
    lock_down()
}
