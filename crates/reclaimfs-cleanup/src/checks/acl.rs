//! Reads the POSIX access control list of something, which can let more people write than its mode says.

use std::io;
use std::os::fd::AsFd;

use rustix::io::Errno;

/// The attribute that holds the list.
pub(super) const ATTRIBUTE: &str = "system.posix_acl_access";

/// The largest value that Linux keeps in an attribute.
const LARGEST: usize = 64 * 1024;

/// Whom a line of the list is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tag {
    Owner,
    User,
    OwningGroup,
    Group,
    Mask,
    Other,
}

/// One line of the list. `id` is the user or group for [`Tag::User`] and [`Tag::Group`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) tag: Tag,
    pub(super) permissions: u16,
    pub(super) id: u32,
}

/// The list of something that is open. `None` if it has none, or its filesystem knows no lists. A list
/// that cannot be read or understood is an error.
pub(super) fn read(open: impl AsFd) -> io::Result<Option<Vec<Entry>>> {
    let mut value = vec![0_u8; LARGEST];
    match rustix::fs::fgetxattr(open, ATTRIBUTE, value.as_mut_slice()) {
        Ok(length) => parse(&value[..length])
            .map(Some)
            .ok_or_else(|| io::Error::other("its access control list is not understood")),
        Err(Errno::NODATA | Errno::OPNOTSUPP) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The format of the kernel: a version, then a tag, permissions and an id for each line, all little
/// endian.
pub(super) fn parse(value: &[u8]) -> Option<Vec<Entry>> {
    let (version, lines) = value.split_first_chunk::<4>()?;
    let (lines, rest) = lines.as_chunks::<8>();
    if u32::from_le_bytes(*version) != 2 || !rest.is_empty() {
        return None;
    }
    let entries: Vec<Entry> = lines
        .iter()
        .map(|&[a, b, c, d, e, f, g, h]| {
            let tag = match u16::from_le_bytes([a, b]) {
                0x01 => Tag::Owner,
                0x02 => Tag::User,
                0x04 => Tag::OwningGroup,
                0x08 => Tag::Group,
                0x10 => Tag::Mask,
                0x20 => Tag::Other,
                _ => return None,
            };
            let permissions = u16::from_le_bytes([c, d]);
            (permissions <= 0o7).then_some(Entry {
                tag,
                permissions,
                id: u32::from_le_bytes([e, f, g, h]),
            })
        })
        .collect::<Option<_>>()?;
    let count = |tag| entries.iter().filter(|entry| entry.tag == tag).count();
    let has_names = count(Tag::User) + count(Tag::Group) > 0;
    let is_whole = [Tag::Owner, Tag::OwningGroup, Tag::Other]
        .into_iter()
        .all(|tag| count(tag) == 1)
        && (count(Tag::Mask) == 1 || count(Tag::Mask) == 0 && !has_names);
    is_whole.then_some(entries)
}
