use std::ffi::c_void;
use std::io;
use std::path::{Path, PathBuf};

use bone_proto::transport;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

use crate::Server;

pub struct Listener {
    path: PathBuf,
    next: std::sync::Mutex<Option<NamedPipeServer>>,
    access: Access,
}

impl Listener {
    pub async fn bind(path: &Path) -> io::Result<Self> {
        let access = Access::for_this_user()?;
        let first = access
            .create(
                ServerOptions::new()
                    .first_pipe_instance(true)
                    .reject_remote_clients(true),
                path,
            )
            .map_err(|e| {
                if e.raw_os_error() == Some(5) {
                    io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("a server is already listening on {}", path.display()),
                    )
                } else {
                    e
                }
            })?;
        Ok(Listener {
            path: path.to_owned(),
            next: std::sync::Mutex::new(Some(first)),
            access,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn unlink(&self) {}

    pub async fn run(&self, server: &Server) -> io::Result<()> {
        self.run_counted(server, tokio::sync::watch::channel(0).0)
            .await
    }

    pub async fn run_counted(
        &self,
        server: &Server,
        clients: tokio::sync::watch::Sender<usize>,
    ) -> io::Result<()> {
        let mut pipe = match self.next.lock().unwrap().take() {
            Some(pipe) => pipe,
            None => self.instance()?,
        };
        let mut failures = 0;
        loop {
            if let Err(e) = pipe.connect().await {
                crate::accept_failed(e, &mut failures).await;
                pipe = self.instance()?;
                continue;
            }
            let connected = std::mem::replace(&mut pipe, self.instance()?);
            let (r, w) = tokio::io::split(connected);
            let server = server.clone();
            clients.send_modify(|n| *n += 1);
            let clients = clients.clone();
            tokio::spawn(async move {
                server.serve(transport::framed(r, w)).await;
                clients.send_modify(|n| *n -= 1);
            });
        }
    }

    fn instance(&self) -> io::Result<NamedPipeServer> {
        self.access
            .create(ServerOptions::new().reject_remote_clients(true), &self.path)
    }
}

struct Access(*mut c_void);

// SAFETY: the descriptor Access points to is only read after it is built and
// is freed once, in Drop, so other threads may hold and use it.
unsafe impl Send for Access {}
// SAFETY: as for Send: shared use only reads the descriptor.
unsafe impl Sync for Access {}

impl Access {
    fn for_this_user() -> io::Result<Self> {
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        let sid = user_sid()?;
        let sddl = format!("D:P(A;;GA;;;{sid})(A;;GA;;;SY)S:(ML;;NW;;;ME)");
        let wide: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
        let mut sd = std::ptr::null_mut();
        // SAFETY: wide is NUL-terminated UTF-16 that outlives the call, and sd is a
        // live out pointer; the optional size pointer may be null.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Access(sd))
    }

    fn create(&self, options: &mut ServerOptions, path: &Path) -> io::Result<NamedPipeServer> {
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        };
        // SAFETY: attrs is a valid SECURITY_ATTRIBUTES that outlives the call, and
        // the descriptor it points to is owned by self.
        unsafe {
            options.create_with_security_attributes_raw(path, (&raw mut attrs).cast::<c_void>())
        }
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        // SAFETY: self.0 came from ConvertStringSecurityDescriptorToSecurityDescriptorW,
        // which is freed with LocalFree, and Drop runs once.
        unsafe { windows_sys::Win32::Foundation::LocalFree(self.0) };
    }
}

fn user_sid() -> io::Result<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: every pointer passed is a live local or buf, sized by the first
    // GetTokenInformation call and 8-byte aligned for TOKEN_USER; the token is
    // closed once; wide is NUL-terminated by ConvertSidToStringSidW, copied, then
    // freed once with LocalFree.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let got = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len);
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if got == 0 {
            return Err(error);
        }
        let user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut wide = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut wide) == 0 {
            return Err(io::Error::last_os_error());
        }
        let n = (0..).take_while(|&i| *wide.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(wide, n));
        LocalFree(wide.cast());
        Ok(sid)
    }
}
