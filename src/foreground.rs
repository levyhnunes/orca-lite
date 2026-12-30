//! Which agent runs in a terminal, asked of the system: the program in the foreground of the
//! shell's terminal. It knows an agent before its first hook, and without any hooks. Only on
//! macOS; elsewhere, hooks alone tell.

use crate::agent_hooks::agent_by_program;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreground {
    /// The shell waits for a command.
    Shell,
    /// An agent, by the name its hooks use.
    Agent(&'static str),
    Other,
}

/// What runs scripts: the agent's name is in the script's path.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const RUNTIMES: &[&str] = &["node", "bun", "deno", "sh", "bash", "zsh"];

/// `claude`, `/opt/bin/claude.exe` or `…/node_modules/@openai/codex/bin/codex.js`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn agent_in_path(path: &str) -> Option<&'static str> {
    let file = Path::new(path).file_name()?.to_str()?;
    let name = file.split('.').next().unwrap_or(file);
    agent_by_program(name).or_else(|| {
        let (_, package) = path.rsplit_once("node_modules/")?;
        package.split('/').take(2).find_map(agent_by_program)
    })
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn agent_in_argv(argv: &[String]) -> Option<&'static str> {
    let (program, args) = argv.split_first()?;
    let file = Path::new(program).file_name()?.to_str()?;
    if !RUNTIMES.contains(&file.trim_start_matches('-')) {
        return agent_in_path(program);
    }
    agent_in_path(args.iter().find(|arg| !arg.starts_with('-'))?)
}

/// `None` when the system does not tell. May block.
#[cfg(target_os = "macos")]
pub fn read(shell: u32) -> Option<Foreground> {
    let group = macos::foreground_group(shell)?;
    // Even in the shell's own group: `exec claude`, or a shell without job control.
    // The leader first: agents start others, and a wrapper script starts the agent.
    let mut members = macos::group_members(group);
    members.sort_unstable_by_key(|pid| (*pid != group, *pid));
    let agent = members
        .into_iter()
        .find_map(|pid| agent_in_argv(&macos::argv(pid)?));
    Some(match agent {
        Some(agent) => Foreground::Agent(agent),
        None if group == shell => Foreground::Shell,
        None => Foreground::Other,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn read(_shell: u32) -> Option<Foreground> {
    None
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{ffi::c_void, mem, ptr};

    /// From `sys/proc_info.h`: the processes of one group.
    const PROC_PGRP_ONLY: u32 = 2;

    /// The process group in the foreground of the terminal `pid` runs in.
    pub fn foreground_group(pid: u32) -> Option<u32> {
        let size = mem::size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: plain old data, for which zeroes are valid.
        let mut info: libc::proc_bsdinfo = unsafe { mem::zeroed() };
        // SAFETY: the buffer is `size` bytes long.
        let read = unsafe {
            libc::proc_pidinfo(
                pid as i32,
                libc::PROC_PIDTBSDINFO,
                0,
                ptr::from_mut(&mut info).cast::<c_void>(),
                size,
            )
        };
        (read == size && info.e_tpgid != 0).then_some(info.e_tpgid)
    }

    pub fn group_members(group: u32) -> Vec<u32> {
        let mut pids = vec![0u32; 256];
        // SAFETY: the length passed is the buffer's own.
        let bytes = unsafe {
            libc::proc_listpids(
                PROC_PGRP_ONLY,
                group,
                pids.as_mut_ptr().cast::<c_void>(),
                mem::size_of_val(pids.as_slice()) as i32,
            )
        };
        pids.truncate(usize::try_from(bytes).unwrap_or(0) / mem::size_of::<u32>());
        pids.retain(|pid| *pid != 0);
        pids
    }

    /// The command line of a process of this user.
    pub fn argv(pid: u32) -> Option<Vec<String>> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
        let mut size = 0usize;
        // SAFETY: without a buffer, only the size is written.
        let sized = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                ptr::null_mut(),
                &mut size,
                ptr::null_mut(),
                0,
            )
        };
        if sized != 0 {
            return None;
        }
        let mut buf = vec![0u8; size];
        // SAFETY: at most `size` bytes are written, and `size` then says how many were.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buf.as_mut_ptr().cast::<c_void>(),
                &mut size,
                ptr::null_mut(),
                0,
            )
        };
        if read != 0 {
            return None;
        }
        buf.truncate(size);
        parse(&buf)
    }

    /// `argc`, the executable's path, padding, then the arguments, each ended by a NUL.
    pub fn parse(buf: &[u8]) -> Option<Vec<String>> {
        let (argc, rest) = buf.split_first_chunk::<4>()?;
        let argc = usize::try_from(i32::from_ne_bytes(*argc)).ok()?;
        let path_end = rest.iter().position(|byte| *byte == 0)?;
        let rest = &rest[path_end..];
        let args = &rest[rest.iter().position(|byte| *byte != 0)?..];
        let args = args.split(|byte| *byte == 0).take(argc);
        Some(
            args.map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(line: &str) -> Option<&'static str> {
        let argv: Vec<_> = line.split(' ').map(str::to_string).collect();
        agent_in_argv(&argv)
    }

    #[test]
    fn agents_are_known_by_their_command_line() {
        assert_eq!(agent("claude --resume"), Some("Claude Code"));
        assert_eq!(agent("/opt/homebrew/bin/codex"), Some("Codex CLI"));
        assert_eq!(agent("agy -i hi"), Some("Antigravity CLI"));
        assert_eq!(agent("grok"), Some("Grok CLI"));
        assert_eq!(agent("node --no-warnings /x/bin/codex"), Some("Codex CLI"));
        assert_eq!(
            agent("node /x/node_modules/@anthropic-ai/claude-code/cli.js"),
            Some("Claude Code")
        );
        assert_eq!(agent("/bin/sh /home/me/bin/claude"), Some("Claude Code"));
    }

    #[test]
    fn other_programs_are_not_agents() {
        for line in [
            "vim claude",
            "-zsh",
            "node /home/me/codex/server.js",
            "git log",
            "",
        ] {
            assert_eq!(agent(line), None, "{line}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_tells_a_command_line() {
        let argv = macos::argv(std::process::id()).unwrap();
        assert_eq!(argv, std::env::args().collect::<Vec<_>>());
        assert_eq!(macos::parse(&[1, 0]), None);
    }
}
