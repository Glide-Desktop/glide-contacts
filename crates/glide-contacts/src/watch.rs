use std::io;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use iced::futures::{SinkExt as _, Stream};
use tokio::io::unix::AsyncFd;
use tokio::time::{Instant, timeout};

/// A sync writes one file after another; wait for the pause after it, but show a long one as it goes.
const QUIET: Duration = Duration::from_millis(300);
const LONGEST: Duration = Duration::from_secs(2);

const FILES: u32 = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_DELETE | libc::IN_CLOSE_WRITE;
const HEADER: usize = size_of::<libc::inotify_event>();

struct Watch {
    events: AsyncFd<OwnedFd>,
    /// The folder of all contacts, and its parent for when it is not there yet.
    root: PathBuf,
    parent: Option<i32>,
}

impl Watch {
    fn new(root: PathBuf) -> io::Result<Self> {
        // SAFETY: inotify_init1 takes no pointers.
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: raw was just opened and has no other owner.
        let events = unsafe { OwnedFd::from_raw_fd(raw) };
        // SAFETY: the descriptor belongs to the AsyncFd, which nothing takes it out of.
        let events = unsafe { AsyncFd::register(events) }?;
        Ok(Self { events, root, parent: None })
    }

    fn add(&self, folder: &Path, mask: u32) -> Option<i32> {
        let folder = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
        // SAFETY: the descriptor is open and the path is NUL-terminated and lives through the call.
        let watch =
            unsafe { libc::inotify_add_watch(self.events.as_raw_fd(), folder.as_ptr(), mask | libc::IN_ONLYDIR) };
        (watch >= 0).then_some(watch)
    }

    /// Watches what is there now. Adding a folder a second time changes nothing.
    fn follow(&mut self) {
        self.parent = self.root.parent().and_then(|parent| self.add(parent, libc::IN_CREATE | libc::IN_MOVED_TO));
        self.add(&self.root, FILES);
        for folder in std::fs::read_dir(&self.root).into_iter().flatten().flatten() {
            self.add(&folder.path(), FILES);
        }
    }

    fn matters(&self, mut events: &[u8]) -> bool {
        let mut matters = false;
        while let Some((header, rest)) = events.split_at_checked(HEADER) {
            let field = |at: usize| [header[at], header[at + 1], header[at + 2], header[at + 3]];
            let (watch, mask) = (i32::from_ne_bytes(field(0)), u32::from_ne_bytes(field(4)));
            let Some((name, rest)) = rest.split_at_checked(u32::from_ne_bytes(field(12)) as usize) else { break };
            let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
            matters |= if self.parent == Some(watch) {
                self.root.file_name().is_some_and(|root| root.as_bytes() == name)
            } else {
                // The service writes to a temporary file and renames it: only the final names count.
                mask & (libc::IN_ISDIR | libc::IN_Q_OVERFLOW) != 0
                    || name.ends_with(b".vcf")
                    || name == crate::book::INDEX.as_bytes()
            };
            events = rest;
        }
        matters
    }

    async fn changed(&self) -> io::Result<()> {
        let mut buffer = [0_u8; 4096];
        loop {
            let read = self.events.readable().await?.try_io(|events| {
                // SAFETY: the buffer is writable for its whole length.
                let read = unsafe { libc::read(events.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
                usize::try_from(read).map_err(|_| io::Error::last_os_error())
            });
            if let Ok(read) = read
                && self.matters(&buffer[..read?])
            {
                return Ok(());
            }
        }
    }
}

/// Once at the start, and again after the saved contacts changed.
pub fn changes(root: &Path) -> impl Stream<Item = ()> + use<> {
    let root = root.to_path_buf();
    iced::stream::channel(1, async move |mut out| {
        let mut watch = Watch::new(root).ok();
        if let Some(watch) = &mut watch {
            watch.follow();
        }
        while out.send(()).await.is_ok() {
            let Some(watch) = &mut watch else { return };
            if watch.changed().await.is_err() {
                return;
            }
            let latest = Instant::now() + LONGEST;
            while Instant::now() < latest && matches!(timeout(QUIET, watch.changed()).await, Ok(Ok(()))) {}
            watch.follow();
        }
    })
}

#[cfg(test)]
mod tests {
    use iced::futures::StreamExt as _;

    use super::*;

    #[test]
    fn a_new_folder_and_its_files_are_noticed_and_other_folders_are_not() {
        let data = std::env::temp_dir().join(format!("glide-contacts-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let root = data.join("kpeoplevcard");
        let phone = root.join("glide-phone-p6");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut changes = std::pin::pin!(changes(&root));
            let soon = Duration::from_secs(20);
            timeout(soon, changes.next()).await.expect("the start").unwrap();

            std::fs::create_dir(data.join("other")).unwrap();
            assert!(timeout(QUIET * 2, changes.next()).await.is_err(), "another program's folder");

            std::fs::create_dir_all(&phone).unwrap();
            timeout(soon, changes.next()).await.expect("the new folder").unwrap();

            std::fs::write(phone.join(".1.vcf.glide.tmp"), "x").unwrap();
            assert!(timeout(QUIET * 2, changes.next()).await.is_err(), "a file still being written");
            std::fs::rename(phone.join(".1.vcf.glide.tmp"), phone.join("1.vcf")).unwrap();
            timeout(soon, changes.next()).await.expect("a new contact").unwrap();

            std::fs::remove_file(phone.join("1.vcf")).unwrap();
            timeout(soon, changes.next()).await.expect("a removed contact").unwrap();
        });
        std::fs::remove_dir_all(&data).unwrap();
    }
}
