//! Ending a program and those it started, on Windows. The system has no
//! process groups that fit: the tree is read from its list of processes.

use std::collections::{BTreeMap, BTreeSet};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};

/// How often the list is read: a program may start another just before it
/// is ended.
const PASSES: usize = 3;

/// A process and the one that started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    id: u32,
    parent: u32,
}

/// `root` and the processes that descend from it, parents first. The
/// number of a parent that has ended may belong to another process by now;
/// that one was `started` after its supposed children.
fn descendants(root: u32, entries: &[Entry], mut started: impl FnMut(u32) -> Option<u64>) -> Vec<u32> {
    let (mut tree, mut next) = (vec![root], 0);

    while let Some(parent) = tree.get(next).copied() {
        next += 1;
        let Some(born) = started(parent) else {
            continue;
        };

        for entry in entries.iter().filter(|entry| entry.parent == parent) {
            if !tree.contains(&entry.id) && started(entry.id).is_some_and(|time| time >= born) {
                tree.push(entry.id);
            }
        }
    }

    tree
}

/// The processes running now.
fn entries() -> Vec<Entry> {
    // SAFETY: the call takes no pointers.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };

    if snapshot == INVALID_HANDLE_VALUE {
        return Vec::new();
    }

    // SAFETY: the call succeeded, so the handle is open and ours.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    // SAFETY: plain data for which all zeroes is a valid value.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut entries = Vec::new();
    // SAFETY: the snapshot is open and the entry says how large it is.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;

    while more {
        entries.push(Entry { id: entry.th32ProcessID, parent: entry.th32ParentProcessID });
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }

    entries
}

struct Process {
    handle: OwnedHandle,
    started: u64,
}

fn open(id: u32) -> Option<Process> {
    // SAFETY: the call takes no pointers.
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };

    if handle.is_null() {
        return None;
    }

    // SAFETY: the call succeeded, so the handle is open and ours.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut times = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: the handle is open and the pointers are to four values.
    let known = unsafe { GetProcessTimes(handle.as_raw_handle(), created, ended, kernel, user) } != 0;
    let started = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
    known.then_some(Process { handle, started })
}

/// Ends the process `id` and all that descend from it.
pub(crate) fn kill_tree(id: u32) {
    // Open until all is done: the system does not give the number of an
    // open process to another one.
    let mut processes: BTreeMap<u32, Option<Process>> = BTreeMap::new();
    let mut ended = BTreeSet::new();

    for _ in 0..PASSES {
        let tree = descendants(id, &entries(), |id| processes.entry(id).or_insert_with(|| open(id)).as_ref().map(|process| process.started));
        let found: Vec<u32> = tree.into_iter().filter(|id| ended.insert(*id)).collect();

        if found.is_empty() {
            break;
        }

        for process in found.iter().filter_map(|id| processes.get(id)?.as_ref()) {
            // SAFETY: the handle is open and allows ending the process.
            unsafe { TerminateProcess(process.handle.as_raw_handle(), 1) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry((id, parent): (u32, u32)) -> Entry {
        Entry { id, parent }
    }

    #[test]
    fn the_tree_has_the_children_of_children_and_nothing_else() {
        let entries: Vec<Entry> = [(0, 0), (4, 0), (10, 4), (11, 10), (12, 11), (13, 10), (20, 4)].map(entry).into();
        assert_eq!(descendants(10, &entries, |id| Some(u64::from(id))), [10, 11, 13, 12]);
        assert_eq!(descendants(0, &entries[..1], |_| Some(0)), [0], "the idle process is its own parent");
    }

    #[test]
    fn a_process_older_than_its_supposed_parent_is_left_alone() {
        let entries: Vec<Entry> = [(10, 4), (11, 10), (12, 10), (13, 10)].map(entry).into();
        let started = |id| [(10, 50), (11, 60), (12, 40)].into_iter().find(|(other, _)| *other == id).map(|(_, time)| time);
        assert_eq!(descendants(10, &entries, started), [10, 11], "the number 10 was used before; 13 cannot be opened");
        assert_eq!(descendants(10, &entries, |_| None), [10]);
    }
}
