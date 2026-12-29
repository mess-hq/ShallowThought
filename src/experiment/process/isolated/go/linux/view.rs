//! One private mount namespace per guard and a fresh root per phase.
//! The workload gets no directory handle outside its root, no privilege
//! to change it and no executable filesystem inside it.

use std::ffi::{CString, c_char};
use std::fs::{File, Permissions};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::ptr;

use rustix::{
    fs::{StatVfsMountFlags as Flags, statvfs},
    process::{chdir, chroot, getpid},
    thread::{self, CapabilitiesSecureBits as Bits, CapabilitySet, CapabilitySets},
};

use super::super::filter;
use super::*;
use crate::experiment::process::isolated::toolchain::{self, Toolchain};

pub(super) struct Root<'a> {
    dir: &'a Path,
    mounted: bool,
}

impl<'a> Root<'a> {
    pub fn new(dir: &'a Path) -> Self {
        Self {
            dir,
            mounted: false,
        }
    }

    pub fn prepare(&mut self, build: Option<(&Toolchain, &str, &str)>) -> Result<()> {
        if let Some((tools, source, imports)) = build {
            let input = self.dir.join("input");
            fs::create_dir(&input)?;

            for (name, bytes) in [(toolchain::SOURCE, source), (toolchain::IMPORTS, imports)] {
                let file = input.join(name);
                File::create_new(&file)?.write_all(bytes.as_bytes())?;
                fs::set_permissions(file, Permissions::from_mode(0o400))?;
            }

            fs::set_permissions(input, Permissions::from_mode(0o500))?;
            self.library(tools)?;
        }

        fs::set_permissions(self.dir, Permissions::from_mode(0o500))?;
        Ok(())
    }

    fn library(&mut self, tools: &Toolchain) -> Result<()> {
        let library = self.dir.join("std");
        fs::create_dir(&library)?;
        ensure(
            Command::new(host::MOUNT)
                .args(["-i", "--bind"])
                .arg(tools.library())
                .arg(&library)
                .status()?
                .success(),
        )?;
        self.mounted = true;
        ensure(
            Command::new(host::MOUNT)
                .args(["-i", "-o", "remount,bind,ro,noexec,nosuid,nodev"])
                .arg(&library)
                .status()?
                .success(),
        )?;
        let flags = statvfs(&library).map_err(io::Error::from)?.f_flag;
        ensure(flags.contains(Flags::RDONLY | Flags::NOEXEC | Flags::NOSUID | Flags::NODEV))
    }

    // Never walk the tree for deletion until the library has detached.
    pub fn release(self) -> Result<()> {
        if self.mounted {
            ensure(
                Command::new(host::UMOUNT)
                    .arg("-i")
                    .arg(self.dir.join("std"))
                    .status()?
                    .success(),
            )?;
        }

        fs::set_permissions(self.dir, Permissions::from_mode(0o700))?;
        let input = self.dir.join("input");

        if input.try_exists()? {
            fs::set_permissions(input, Permissions::from_mode(0o700))?;
        }

        Ok(())
    }
}

pub(super) struct View {
    root: CString,
    fd: OwnedFd,
    args: Vec<CString>,
    env: Vec<CString>,
    code: Vec<libc::sock_filter>,
    pid: usize,
}

impl View {
    pub fn new(root: &Path, image: &File, name: &str, policy: &Policy) -> Result<Self> {
        let args = match name {
            toolchain::COMPILE => policy.compile.as_slice(),
            toolchain::LINK => policy.link.as_slice(),
            "artifact" => &[],
            _ => return Err(Error::Damaged),
        };

        let args = strings(std::iter::once(name).chain(args.iter().map(String::as_str)))?;
        let env = strings(policy.environment.iter().map(String::as_str))?;
        let root = CString::new(root.as_os_str().as_bytes()).map_err(|_| Error::Damaged)?;
        let fd = rustix::io::fcntl_dupfd_cloexec(image, 256).map_err(io::Error::from)?;
        let (program, pid) = filter::build(fd.as_raw_fd() as u32);
        let code = program
            .into_iter()
            .map(|filter::Instruction(code, jt, jf, k)| libc::sock_filter { code, jt, jf, k })
            .collect();
        Ok(Self {
            root,
            fd,
            args,
            env,
            code,
            pid,
        })
    }

    pub fn install(mut self, command: &mut Command) {
        let setup = move || {
            chroot(self.root.as_c_str())?;
            chdir(c"/scratch")?;
            thread::set_capabilities_secure_bits(Bits::NO_ROOT | Bits::NO_ROOT_LOCKED)?;
            thread::set_no_new_privs(true)?;
            thread::set_capabilities(
                None,
                CapabilitySets {
                    effective: CapabilitySet::empty(),
                    permitted: CapabilitySet::empty(),
                    inheritable: CapabilitySet::empty(),
                },
            )?;
            self.execute()
        };

        // SAFETY: All buffers, pointers' backing storage and descriptors
        // were prepared before fork. The hook uses only stack storage and
        // system calls. Failure returns through the spawn error pipe.
        unsafe { command.pre_exec(setup) };
    }

    fn execute(&mut self) -> io::Result<()> {
        let args = pointers(&self.args);
        let env = pointers(&self.env);
        self.code[self.pid].k = getpid().as_raw_nonzero().get() as u32;
        let program = libc::sock_fprog {
            len: self.code.len() as u16,
            filter: self.code.as_mut_ptr(),
        };
        // SAFETY: The kernel copies the entire live array in this call.
        // There are no concurrent mutations in the forked child.
        let installed = unsafe {
            libc::syscall(
                libc::SYS_seccomp,
                libc::SECCOMP_SET_MODE_FILTER,
                0,
                &program,
            )
        };

        if installed != 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: The image descriptor and both null-terminated arrays of
        // C strings live through the syscall. Success never returns.
        unsafe {
            libc::syscall(
                libc::SYS_execveat,
                self.fd.as_raw_fd(),
                c"".as_ptr(),
                args.as_ptr(),
                env.as_ptr(),
                libc::AT_EMPTY_PATH,
            )
        };
        Err(io::Error::last_os_error())
    }
}

fn strings<'a>(values: impl Iterator<Item = &'a str>) -> Result<Vec<CString>> {
    let list = values
        .map(|s| CString::new(s).map_err(|_| Error::Damaged))
        .collect::<Result<Vec<_>>>()?;
    ensure(list.len() < 32)?;
    Ok(list)
}

fn pointers(strings: &[CString]) -> [*const c_char; 32] {
    let mut output = [ptr::null(); 32];

    for (slot, s) in output.iter_mut().zip(strings) {
        *slot = s.as_ptr();
    }

    output
}
