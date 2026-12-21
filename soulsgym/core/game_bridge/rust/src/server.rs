//! TCP control server for the client's commands.

use anyhow::Result;
use std::io::{BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;

use crate::gamepad::set_gamepad;
use crate::stepper::{TICKS, call, set_step_mode, step};

/// Serve the client's commands. Accepts one client at a time and reports to it whether `install`
/// succeeded. A disconnect ends step mode to avoid freezing the game after its client exited or
/// crashed.
pub(crate) fn control_server(install: Result<()>) {
    // Port the DLL listens on. Must match the default port of the Python GameBridge.
    const CONTROL_PORT: u16 = 51285;
    let listener = TcpListener::bind(("127.0.0.1", CONTROL_PORT)).expect("control port is taken");
    // Version of the protocol. Must match the protocol version of the Python GameBridge.
    const PROTOCOL_VERSION: u32 = 1;
    // Every new client first gets the protocol version, then the install error as its length and
    // message. An empty message means the DLL is ready.
    let message = install.err().map_or(String::new(), |e| format!("{e:#}"));
    let status = [
        &PROTOCOL_VERSION.to_le_bytes()[..],
        &(message.len() as u32).to_le_bytes(),
        message.as_bytes(),
    ]
    .concat();
    for connection in listener.incoming() {
        let Ok(mut stream) = connection else { continue };
        if stream
            .set_nodelay(true)
            .and_then(|_| stream.write_all(&status))
            .is_ok()
        {
            let mut reader = BufReader::new(&stream); // Buffer reads to avoid multiple reads per op
            while serve_command(&mut reader, &stream).is_ok() {}
        }
        set_step_mode(false);
    }
}

/// Commands on the control socket, each a one-byte opcode followed by its payload. Must match the
/// Python GameBridge.
#[repr(u8)]
#[derive(Clone, Copy)]
enum Op {
    StepMode = 0,
    Step = 1,
    Call = 2,
}

impl Op {
    /// Payload length in bytes.
    fn len(self) -> usize {
        match self {
            Op::StepMode => 1, // u8 enable
            Op::Step => 17,    // u32 ticks, 12 bytes XINPUT_GAMEPAD, u8 render
            Op::Call => 40,    // u64 function, 4 u64 arguments
        }
    }
}

impl From<u8> for Op {
    fn from(byte: u8) -> Op {
        match byte {
            0 => Op::StepMode,
            1 => Op::Step,
            2 => Op::Call,
            _ => panic!("unknown control opcode {byte}"),
        }
    }
}

/// Command from the client, decoded from its opcode and payload.
enum Command {
    /// Enter or leave step mode. Replies the tick count once the game is paused.
    StepMode { enable: bool },
    /// Run `ticks` ticks with the given gamepad. Replies the tick count.
    Step {
        ticks: u32,
        gamepad: [u8; 12],
        render: bool,
    },
    /// Call a game function. Replies its return value.
    Call { function: usize, args: [u64; 4] },
}

impl Command {
    /// Decode the payload of a command with opcode `op`.
    fn decode(op: Op, payload: &[u8]) -> Command {
        match op {
            Op::StepMode => Command::StepMode {
                enable: payload[0] != 0,
            },
            Op::Step => Command::Step {
                ticks: u32::from_le_bytes(payload[..4].try_into().unwrap()),
                gamepad: payload[4..16].try_into().unwrap(),
                render: payload[16] != 0,
            },
            Op::Call => {
                let [function, args @ ..]: [u64; 5] = std::array::from_fn(|i| {
                    u64::from_le_bytes(payload[8 * i..8 * i + 8].try_into().unwrap())
                });
                Command::Call {
                    function: function as usize,
                    args,
                }
            }
        }
    }
}

/// Read one command from the client, execute it and send its reply.
fn serve_command(
    reader: &mut BufReader<&TcpStream>,
    mut stream: &TcpStream,
) -> std::io::Result<()> {
    let mut byte = [0u8];
    reader.read_exact(&mut byte)?;
    let op = Op::from(byte[0]);
    let mut payload = vec![0; op.len()];
    reader.read_exact(&mut payload)?;
    let reply = match Command::decode(op, &payload) {
        Command::StepMode { enable } => {
            set_step_mode(enable);
            TICKS.load(Ordering::Relaxed)
        }
        Command::Step {
            ticks,
            gamepad,
            render,
        } => {
            set_gamepad(gamepad);
            step(ticks, render);
            TICKS.load(Ordering::Relaxed)
        }
        // SAFETY: Not guaranteed. We trust the client to send a valid game function.
        Command::Call { function, args } => unsafe { call(function, args) },
    };
    stream.write_all(&reply.to_le_bytes())
}
