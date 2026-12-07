use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use bone_proto::transport;
use tokio::net::{UnixListener, UnixStream};

use crate::Server;

pub struct Listener {
    listener: UnixListener,
    path: PathBuf,
    id: (u64, u64),
}

impl Listener {
    pub async fn bind(path: &Path) -> io::Result<Self> {
        transport::own_socket_dir(path)?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
        }
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_socket() => {
                if UnixStream::connect(path).await.is_ok() {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("a server is already listening on {}", path.display()),
                    ));
                }
                std::fs::remove_file(path)?;
            }
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} exists and is not a socket", path.display()),
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Listener {
            listener,
            path: path.to_owned(),
            id: file_id(path)?,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn unlink(&self) {
        if file_id(&self.path).is_ok_and(|id| id == self.id) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    pub async fn run(&self, server: &Server) -> io::Result<()> {
        self.run_counted(server, tokio::sync::watch::channel(0).0)
            .await
    }

    pub async fn run_counted(
        &self,
        server: &Server,
        clients: tokio::sync::watch::Sender<usize>,
    ) -> io::Result<()> {
        let mut failures = 0;
        loop {
            let (stream, _) = match self.listener.accept().await {
                Ok(accepted) => accepted,
                Err(e) => {
                    crate::accept_failed(e, &mut failures).await;
                    continue;
                }
            };
            let (r, w) = stream.into_split();
            let server = server.clone();
            clients.send_modify(|n| *n += 1);
            let clients = clients.clone();
            tokio::spawn(async move {
                server.serve(transport::framed(r, w)).await;
                clients.send_modify(|n| *n -= 1);
            });
        }
    }
}

fn file_id(path: &Path) -> io::Result<(u64, u64)> {
    std::fs::symlink_metadata(path).map(|m| (m.dev(), m.ino()))
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.unlink();
    }
}
