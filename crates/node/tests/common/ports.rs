use std::net::TcpListener;
use std::sync::Mutex;

// Cluster ports must stay below the kernel's ephemeral range (Linux default
// 32768-60999). Between probing and starting or restarting a node, an outgoing
// connection can take its port and hold it even in TIME_WAIT.
const PORT_POOL_START: u16 = 20_000;
const PORT_POOL_END: u16 = 32_768;
const SLOT_SIZE: u16 = 16;
const SLOTS: u16 = (PORT_POOL_END - PORT_POOL_START) / (SLOT_SIZE + 1);
const DATA_START: u16 = PORT_POOL_START + SLOTS;

// The first SLOTS ports are guards, one per block of SLOT_SIZE data ports.
// Keep them until process exit so even binaries with the same starting slot
// cannot claim overlapping blocks while the data listeners are down.
static GUARDS: Mutex<Vec<TcpListener>> = Mutex::new(Vec::new());

pub fn free_base_port(span: u16) -> u16 {
    let blocks = span.div_ceil(SLOT_SIZE);
    assert!((1..=SLOTS).contains(&blocks));
    let mut guards = GUARDS.lock().expect("port allocation lock");
    let start = (std::process::id() % u32::from(SLOTS)) as u16;
    for offset in 0..SLOTS {
        let slot = (start + guards.len() as u16 + offset) % SLOTS;
        if slot + blocks > SLOTS {
            continue;
        }
        let bind = |port| TcpListener::bind(("127.0.0.1", port));
        let Ok(reserved) = (0..blocks)
            .map(|i| bind(PORT_POOL_START + slot + i))
            .collect::<Result<Vec<_>, _>>()
        else {
            continue;
        };
        let base = DATA_START + slot * SLOT_SIZE;
        let probes = (0..span)
            .map(|i| bind(base + i))
            .collect::<Result<Vec<_>, _>>();
        if probes.is_ok() {
            guards.extend(reserved);
            return base;
        }
    }
    panic!("failed to allocate {span} contiguous loopback ports");
}
