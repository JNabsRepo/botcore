//! Runs a package's WebAssembly module inside Bot Core, for one call.
//!
//! The module speaks `bc.capability.wasm/1`: it gets one `bc.node-call/1` in its
//! own memory and leaves one `bc.node-result/1` there. It imports nothing, so
//! it has no file, network, clock or program to reach. The caller's memory and
//! time limits are enforced here, and each call gets a fresh instance. The same
//! bytes give the same answer on every computer Bot Core runs on.
//!
//! The author kit includes this file by path, so `bc-kit conform` runs a module
//! exactly as the host will.
use std::time::Instant;
use wasmi::{
    CompilationMode, Config, Engine, Instance, Linker, Memory, Module, ResumableCall, Store,
    StoreLimits, StoreLimitsBuilder, Val,
};

/// Work done between two looks at the clock, a few milliseconds of it.
const SLICE: u64 = 5_000_000;

pub struct Limits {
    pub memory_mib: usize,
    pub output_bytes: usize,
    pub deadline: Instant,
}

struct Run {
    store: Store<StoreLimits>,
    instance: Instance,
    memory: Memory,
    deadline: Instant,
}

/// One call. An error is the host's own code for it.
pub fn call(module: &[u8], call: &[u8], limits: &Limits) -> Result<Vec<u8>, &'static str> {
    let mut run = Run::new(module, limits)?;
    let size = i32::try_from(call.len()).map_err(|_| "MODULE_FAILED")?;
    let at = run.ask("bc_cap_input", &[Val::I32(size)])?;
    if at == 0 {
        return Err("MODULE_FAILED");
    }
    let memory = run.memory;
    memory
        .write(&mut run.store, at, call)
        .map_err(|_| "MODULE_FAILED")?;
    let at = run.ask("bc_cap_run", &[])?;
    let size = run.ask("bc_cap_len", &[])?;
    if size > limits.output_bytes {
        return Err("OUTPUT_LIMIT");
    }
    let mut result = vec![0; size];
    memory
        .read(&run.store, at, &mut result)
        .map_err(|_| "MODULE_FAILED")?;
    Ok(result)
}

impl Run {
    fn new(bytes: &[u8], limits: &Limits) -> Result<Self, &'static str> {
        let mut config = Config::default();
        config
            .consume_fuel(true)
            .compilation_mode(CompilationMode::Lazy);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes).map_err(|_| "MODULE_FAILED")?;
        if module.imports().next().is_some() {
            return Err("MODULE_FAILED");
        }
        let room = StoreLimitsBuilder::new()
            .memory_size(limits.memory_mib << 20)
            .memories(1)
            .instances(1)
            .build();
        let mut store = Store::new(&engine, room);
        store.limiter(|room| room);
        store.set_fuel(SLICE).map_err(|_| "MODULE_FAILED")?;
        // Rust's modules have no start function. One that does would run here,
        // on a single slice of work.
        let instance = Linker::new(&engine)
            .instantiate_and_start(&mut store, &module)
            .map_err(|_| "MODULE_FAILED")?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or("MODULE_FAILED")?;
        Ok(Run {
            store,
            instance,
            memory,
            deadline: limits.deadline,
        })
    }

    /// Call one export that answers with a whole number, and stop it when the
    /// time is up.
    fn ask(&mut self, export: &str, given: &[Val]) -> Result<usize, &'static str> {
        let export = self
            .instance
            .get_func(&self.store, export)
            .ok_or("MODULE_FAILED")?;
        let mut answer = [Val::I32(0)];
        let mut state = export
            .call_resumable(&mut self.store, given, &mut answer)
            .map_err(|_| "MODULE_FAILED")?;
        loop {
            state = match state {
                ResumableCall::Finished => break,
                ResumableCall::HostTrap(_) => return Err("MODULE_FAILED"),
                ResumableCall::OutOfFuel(paused) => {
                    if Instant::now() >= self.deadline {
                        return Err("TIMEOUT");
                    }
                    let more = SLICE.max(paused.required_fuel());
                    self.store.set_fuel(more).map_err(|_| "MODULE_FAILED")?;
                    paused
                        .resume(&mut self.store, &mut answer)
                        .map_err(|_| "MODULE_FAILED")?
                }
            };
        }
        match answer {
            [Val::I32(n)] => Ok(n as u32 as usize),
            _ => Err("MODULE_FAILED"),
        }
    }
}
