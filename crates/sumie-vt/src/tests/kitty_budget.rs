use super::{KITTY_BLUE_FRAME, KITTY_RED};
use crate::{Terminal, check, ffi};
use std::ptr::from_ref;
use sumie_core::graphics::{ImageSource, PixelFormat};

const GREEN_FRAME: &str = "a=f,f=32,i=7,s=1,v=1;AP8A/w==";
const NEW_FRAME_FULL: &str = "i=7,r=2;ENOSPC: animation frame storage full";

fn set_limit(vt: &Terminal, limit: u64) {
    // SAFETY: The terminal is live; option 16 reads a u64 during the call.
    check(unsafe { ffi::ghostty_terminal_set(vt.raw, 16, from_ref(&limit).cast()) }).unwrap();
}

fn terminal(limit: u64) -> Terminal {
    let mut vt = Terminal::new(6, 3).unwrap();
    vt.resize_pixels(6, 3, [8, 16]).unwrap();
    set_limit(&vt, limit);
    vt
}

fn kitty(vt: &mut Terminal, command: &str, reply: &str) {
    vt.write(format!("\x1b_G{command}\x1b\\").as_bytes());
    let mut actual = Vec::new();
    vt.drain_replies(|bytes| actual.extend_from_slice(bytes));
    if reply.is_empty() {
        assert!(actual.is_empty(), "{command}");
    } else {
        assert_eq!(
            actual,
            format!("\x1b_G{reply}\x1b\\").as_bytes(),
            "{command}"
        );
    }
}

#[test]
fn kitty_root_conversion_validates_and_reserves_before_mutating() {
    const RGB: &[u8] = &[255, 0, 0, 0, 0, 255];
    const COMPOSE: &str = "a=c,i=7,r=1,c=1,w=1,h=1,x=1";
    let mut vt = terminal(6);
    kitty(&mut vt, "a=T,f=24,i=7,s=2,v=1,C=1;/wAAAAD/", "i=7;OK");
    let original = vt.render_snapshot().unwrap();
    let root = &original.images[0];
    assert_eq!(root.image.format, PixelFormat::Rgb);
    for (command, reply) in [
        (
            "a=f,f=32,i=7,s=1,v=1,c=9;AP8A/w==",
            "i=7,r=2;EINVAL: base frame not found",
        ),
        (COMPOSE, "i=7;ENOSPC: animation frame storage full"),
        (
            "a=f,f=32,i=7,s=1,v=1,r=1;AP8A/w==",
            "i=7,r=1;ENOSPC: animation frame storage full",
        ),
    ] {
        kitty(&mut vt, command, reply);
        assert_eq!(
            vt.render_snapshot().unwrap().images.as_slice(),
            std::slice::from_ref(root)
        );
        assert_eq!(vt.pixels(root), Some(RGB));
    }

    set_limit(&vt, 9);
    kitty(&mut vt, "a=t,f=24,i=8,s=1,v=1;AP8A", "i=8;OK");
    kitty(&mut vt, GREEN_FRAME, NEW_FRAME_FULL);
    assert_eq!(vt.pixels(root), Some(RGB));
    kitty(&mut vt, "a=p,i=8,C=1", "i=8;OK");
    kitty(&mut vt, COMPOSE, "i=7;OK");
    let snapshot = vt.render_snapshot().unwrap();
    assert_eq!(snapshot.images.len(), 1);
    let updated = &snapshot.images[0];
    assert_eq!(updated.image.format, PixelFormat::Rgba);
    assert_ne!(updated.image.generation, root.image.generation);
    assert_eq!(
        vt.pixels(updated),
        Some([255, 0, 0, 255, 255, 0, 0, 255].as_slice())
    );
}

#[test]
fn kitty_frame_capacity_is_charged_until_freed() {
    let mut vt = terminal(8);
    kitty(&mut vt, KITTY_RED, "i=7,p=2;OK");
    kitty(&mut vt, GREEN_FRAME, NEW_FRAME_FULL);

    for (remove_last, limit) in [(false, 40), (true, 4)] {
        set_limit(&vt, 512);
        kitty(&mut vt, KITTY_RED, "i=7,p=2;OK");
        kitty(&mut vt, GREEN_FRAME, "i=7,r=2;OK");
        kitty(&mut vt, KITTY_BLUE_FRAME, "i=7,r=3;OK");
        kitty(&mut vt, "a=d,d=f,i=7,r=3", "");
        if remove_last {
            kitty(&mut vt, "a=d,d=f,i=7,r=2", "");
        }
        // 40 bytes fits the root plus one frame record and its pixels,
        // but not an allocation with unused frame slots.
        set_limit(&vt, limit);
        assert_eq!(
            vt.render_snapshot().unwrap().images.len(),
            usize::from(remove_last)
        );
    }
}

#[test]
fn kitty_frame_deletion_preserves_or_refreshes_the_displayed_revision() {
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    let mut vt = terminal(512);
    kitty(&mut vt, KITTY_RED, "i=7,p=2;OK");
    kitty(&mut vt, GREEN_FRAME, "i=7,r=2;OK");
    kitty(&mut vt, KITTY_BLUE_FRAME, "i=7,r=3;OK");
    kitty(&mut vt, "a=a,i=7,c=2,s=1", "");
    let mut viewer = vt.render_snapshot().unwrap().images[0].clone();
    assert_eq!(vt.pixels(&viewer), Some(GREEN.as_slice()));

    for (command, reply, expected, changed) in [
        ("a=d,d=f,i=7,r=2", "", BLUE, true),
        ("a=d,d=f,i=7,r=1", "", BLUE, false),
        (GREEN_FRAME, "i=7,r=2;OK", BLUE, false),
        ("a=a,i=7,c=2,s=1", "", GREEN, true),
        ("a=d,d=f,i=7,r=9", "", BLUE, true),
    ] {
        kitty(&mut vt, command, reply);
        let snapshot = vt.render_snapshot().unwrap();
        let shown = &snapshot.images[0];
        assert_eq!(shown.image.generation != viewer.image.generation, changed);
        assert!(vt.refresh_viewer(&mut viewer).unwrap());
        assert_eq!(&viewer, shown);
        assert_eq!(vt.pixels(&viewer), Some(expected.as_slice()));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn kitty_file_transfers_keep_temporary_files_and_reject_links() {
    use std::{fs, os::unix::fs::symlink, path::PathBuf};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let dir = PathBuf::from(format!("/dev/shm/sumie-kitty-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let source = scratch.0.join("tty-graphics-protocol");
    let link = scratch.0.join("symlink");
    let hard_link = scratch.0.join("hardlink");
    let pixels = [255, 0, 0];
    fs::write(&source, pixels).unwrap();
    symlink(&source, &link).unwrap();

    let mut vt = terminal(512);
    let mut query = |medium, path: &std::path::Path| {
        let payload = base64_path(path.as_os_str().as_encoded_bytes());
        vt.write(format!("\x1b_Ga=q,t={medium},i=7,f=24,s=1,v=1;{payload}\x1b\\").as_bytes());
        let mut reply = Vec::new();
        vt.drain_replies(|bytes| reply.extend_from_slice(bytes));
        reply
    };
    let ok = b"\x1b_Gi=7;OK\x1b\\";
    let invalid = b"\x1b_Gi=7;EINVAL: invalid data\x1b\\";
    assert_eq!(query('t', &source), ok);
    assert_eq!(fs::read(&source).unwrap(), pixels);
    assert_eq!(query('f', &link), invalid);
    fs::hard_link(&source, &hard_link).unwrap();
    let reply = query('f', &hard_link);
    assert_ne!(reply, ok, "Kitty hard-link query returned OK");
    assert_eq!(reply, invalid);
}

/// A named shm object containing one RGB pixel at `offset` and zeroes elsewhere.
struct Shm<'a>(&'a str);

impl<'a> Shm<'a> {
    fn create(name: &'a str, size: usize, offset: usize, rgb: [u8; 3]) -> Self {
        use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};
        use rustix::shm::{self, Mode, OFlags};

        let _ = shm::unlink(name);
        let fd = shm::open(
            name,
            OFlags::CREATE | OFlags::EXCL | OFlags::RDWR,
            Mode::RUSR | Mode::WUSR,
        )
        .unwrap();
        let object = Self(name);
        rustix::fs::ftruncate(&fd, size as u64).unwrap();
        let len = offset + rgb.len();
        // SAFETY: This test owns the new object, and the pixel fits in the mapping.
        unsafe {
            let ptr = mmap(
                std::ptr::null_mut(),
                len,
                ProtFlags::WRITE,
                MapFlags::SHARED,
                &fd,
                0,
            )
            .unwrap();
            ptr.byte_add(offset).cast::<[u8; 3]>().write(rgb);
            munmap(ptr, len).unwrap();
        }
        object
    }
}

impl Drop for Shm<'_> {
    fn drop(&mut self) {
        let _ = rustix::shm::unlink(self.0);
    }
}

#[test]
fn kitty_shared_memory_checks_range_pixels_and_unlink() {
    use rustix::shm::{self, Mode, OFlags};

    let name = format!("/sumie-shm-{}", std::process::id());
    let name = name.as_str();
    let nested = format!("/{name}");
    // Linux strips the slash; macOS names a different object without it.
    let bare = if cfg!(target_os = "macos") {
        &name[1..]
    } else {
        name
    };
    #[cfg(target_os = "linux")]
    let sem = format!("/sem.{}", &name[1..]);
    #[cfg(target_os = "linux")]
    let oversize = sumie_core::graphics::IMAGE_BUDGET + 1;
    let page = rustix::param::page_size();
    let pixel = page + 1;
    let size = 2 * page;
    let invalid = "i=7;EINVAL: invalid data";
    let mut vt = terminal(512);
    for (object, sent, len, offset, action, extra, reply) in [
        (name, nested.as_str(), size, pixel, 'T', "", invalid),
        #[cfg(target_os = "linux")]
        (sem.as_str(), &sem[1..], size, pixel, 'T', "", invalid),
        #[cfg(target_os = "linux")]
        (name, name, oversize, pixel, 'T', "", invalid),
        (name, name, size, size - 2, 'T', ",S=3", invalid),
        (name, name, size, pixel, 'T', ",S=4", invalid),
        #[cfg(target_os = "macos")]
        (name, &name[1..], size, pixel, 'T', "", invalid),
        (bare, &name[1..], size, pixel, 'T', ",m=1", "i=7;OK"),
        (name, name, size, pixel, 'f', ",r=1,S=4", "i=7,r=1;OK"),
    ] {
        let rgb = if action == 'f' {
            [5, 17, 29]
        } else {
            [31, 63, 127]
        };
        let _object = Shm::create(object, len, pixel, rgb);
        let payload = base64_path(sent.as_bytes());
        let command = format!("a={action},t=s,f=24,i=7,s=1,v=1,C=1,O={offset}{extra};{payload}");
        kitty(&mut vt, &command, reply);
        let reopened = shm::open(object, OFlags::RDONLY, Mode::empty());
        if reply == invalid {
            assert!(reopened.is_ok(), "rejected object unlinked: {command}");
        } else {
            assert_eq!(
                reopened.unwrap_err(),
                rustix::io::Errno::NOENT,
                "Kitty shared memory still named after transfer"
            );
            let snapshot = vt.render_snapshot().unwrap();
            assert_eq!(&vt.pixels(&snapshot.images[0]).unwrap()[..3], &rgb);
        }
    }
}

fn base64_path(path: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(path.len().div_ceil(3) * 4);
    for chunk in path.chunks(3) {
        let bytes = [0, 1, 2].map(|i| u32::from(chunk.get(i).copied().unwrap_or(0)));
        let word = bytes[0] << 16 | bytes[1] << 8 | bytes[2];
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= chunk.len() {
                char::from(ALPHABET[(word >> shift) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}
