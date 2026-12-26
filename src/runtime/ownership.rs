//! Detect loss or replacement of files underlying an active local writer.
//! An open descriptor alone can remain writable after the name disappears.
//! Keep the actual OS lock for the lifetime of this sentinel.
use super::*;

pub(super) struct Owner<'a> {
    root: &'a Path,
    _guard: &'a File,
    lock: platform::Mark,
    database: platform::Mark,
    identity: Option<(u64, String, String)>,
}

fn same(held: &platform::Mark, current: &platform::Mark) -> bool {
    held.regular && held == current
}

impl<'a> Owner<'a> {
    pub(super) fn bind(root: &'a Path, guard: &'a File) -> R<Self> {
        let owner = Self {
            root,
            _guard: guard,
            lock: platform::mark_open(guard).map_err(ioerr)?,
            database: platform::mark_path(&root.join("owner.redb")).map_err(ioerr)?,
            identity: None,
        };
        owner.check()?;
        Ok(owner)
    }

    fn locked(&self) -> bool {
        platform::mark_path(&self.root.join("writer.lock")).is_ok_and(|m| same(&self.lock, &m))
    }

    pub(super) fn check(&self) -> R<()> {
        if !self.locked()
            || !platform::mark_path(&self.root.join("owner.redb"))
                .is_ok_and(|m| same(&self.database, &m))
        {
            return Err("STORE_UNAVAILABLE".into());
        }
        Ok(())
    }

    pub(super) fn identify(&mut self, generation: u64, project: &str, run: &str) {
        self.identity = Some((generation, project.to_owned(), run.to_owned()));
    }

    pub(super) fn matches(&self, msg: &Value) -> bool {
        self.identity
            .as_ref()
            .is_some_and(|(generation, project, run)| {
                msg["generation"] == *generation
                    && msg["worker_project"] == project.as_str()
                    && msg["worker_run"] == run.as_str()
            })
    }
}

impl Drop for Owner<'_> {
    fn drop(&mut self) {
        // Unexpected exits are interruptions. Leave durable state and
        // checkpoint untouched. Never clear somebody else's ready marker.
        if self.identity.is_some() && self.locked() {
            let path = self.root.join("ready");
            if let Ok(v) = read(&path, 4096).and_then(|b| registry::parse(&b))
                && v["pid"] == std::process::id()
                && self.identity.as_ref().is_some_and(|(g, p, r)| {
                    v["generation"] == *g && v["project"] == p.as_str() && v["run"] == r.as_str()
                })
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}
