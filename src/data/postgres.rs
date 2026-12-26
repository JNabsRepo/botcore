//! PostgreSQL v3 extended protocol. The database is separately administered.
//! Production connections support only a private, owner-provisioned Unix socket.
use super::*;
use std::{
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    },
    time::{Duration, Instant},
};
const DEADLINE: Duration = Duration::from_secs(2);
trait Wire: Read + Write {}
impl Wire for UnixStream {}
#[cfg(test)]
impl Wire for std::net::TcpStream {}
type Rows = Vec<Vec<String>>;
struct Pg {
    socket: Box<dyn Wire>,
}
fn frame(b: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    if tag != 0 {
        b.push(tag)
    }
    b.extend(((payload.len() + 4) as u32).to_be_bytes());
    b.extend(payload)
}
fn read_n<const N: usize>(slice: &mut &[u8]) -> R<[u8; N]> {
    let mut b = [0; N];
    slice.read_exact(&mut b).map_err(|_| BAD)?;
    Ok(b)
}
fn parse_row(mut b: &[u8]) -> R<Vec<String>> {
    let count = u16::from_be_bytes(read_n(&mut b)?);
    need(count <= 16, BAD)?;
    let mut row = Vec::new();
    for _ in 0..count {
        let len = u32::from_be_bytes(read_n(&mut b)?) as usize;
        need(len <= b.len(), BAD)?;
        row.push(std::str::from_utf8(&b[..len]).map_err(|_| BAD)?.to_string());
        b = &b[len..];
    }
    need(b.is_empty(), BAD)?;
    Ok(row)
}
fn sqlerror(b: &[u8]) -> &'static str {
    for part in b.split(|x| *x == 0) {
        return match part {
            b"C40001" | b"C40P01" => "SERIALIZATION",
            b"C55P03" => "BUSY",
            b"C42501" => "FORBIDDEN",
            b"C42P01" | b"C42703" => "UNSUPPORTED_VERSION",
            _ => continue,
        };
    }
    "POSTGRES_ERROR"
}
fn frames(sql: &str, args: &[&str]) -> Vec<u8> {
    let mut b = vec![];
    let mut parse = vec![0];
    parse.extend(sql.as_bytes());
    parse.extend([0, 0, 0]);
    frame(&mut b, b'P', &parse);
    let mut bind = vec![0, 0, 0, 0];
    bind.extend((args.len() as u16).to_be_bytes());
    for arg in args {
        bind.extend((arg.len() as u32).to_be_bytes());
        bind.extend(arg.as_bytes());
    }
    bind.extend([0, 0]);
    frame(&mut b, b'B', &bind);
    frame(&mut b, b'D', &[b'P', 0]);
    frame(&mut b, b'E', &[0; 5]);
    frame(&mut b, b'S', &[]);
    b
}
impl Pg {
    fn connect(root: &Path, alias: &str, role: &str) -> R<Self> {
        need(valid(alias), BAD)?;
        let config = parse(&read(&root.join(".data/postgres").join(alias), 4096)?)?;
        let db = id(&config["database"])?;
        let socket = Self::socket(root, &config)?;
        let mut c = Self { socket };
        let fields = format!(
            "user\0{role}\0database\0{db}\0client_encoding\0UTF8\0application_name\0botcore\0options\0-c statement_timeout=1500 -c lock_timeout=1000 -c synchronous_commit=on -c idle_in_transaction_session_timeout=2000\0\0"
        );
        let mut startup = 196608u32.to_be_bytes().to_vec();
        startup.extend(fields.as_bytes());
        let mut b = vec![];
        frame(&mut b, 0, &startup);
        c.exchange(&b, true)?;
        let check=c.one("SELECT current_user, current_setting('server_version_num'), pg_is_in_recovery(), current_setting('fsync'), current_setting('synchronous_commit')",&[])?;
        need(
            check.len() == 5
                && check[0] == role
                && matches!(check[1].parse::<u32>(), Ok(170000..=189999))
                && check[2..] == ["f", "on", "on"],
            "PROFILE_UNAVAILABLE",
        )?;
        Ok(c)
    }
    fn socket(root: &Path, cfg: &Value) -> R<Box<dyn Wire>> {
        #[cfg(test)]
        if let Some(port) = cfg["disposable_port"].as_u64() {
            use std::net::{Ipv4Addr, SocketAddr, TcpStream};
            need(
                matches!(port, 57117 | 57118)
                    && std::env::var("BC_PG_DISPOSABLE").ok() == Some(port.to_string()),
                "PROFILE_UNAVAILABLE",
            )?;
            let tcp = TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port as u16)),
                DEADLINE,
            )
            .map_err(|_| IO)?;
            tcp.set_read_timeout(Some(DEADLINE)).map_err(|_| IO)?;
            tcp.set_write_timeout(Some(DEADLINE)).map_err(|_| IO)?;
            return Ok(Box::new(tcp));
        }
        let path = Path::new(cfg["socket"].as_str().ok_or("BINDING_REQUIRED")?);
        need(
            path.is_absolute()
                && !path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir)),
            "BINDING_REQUIRED",
        )?;
        regular(path)?;
        let dir = fs::metadata(path.parent().ok_or(BAD)?).map_err(|_| IO)?;
        let meta = fs::metadata(path).map_err(|_| IO)?;
        let user = fs::metadata(root).map_err(|_| IO)?.uid();
        need(
            meta.file_type().is_socket()
                && dir.uid() == user
                && meta.uid() == user
                && dir.mode() & 0o077 == 0,
            "FORBIDDEN",
        )?;
        let s = UnixStream::connect(path).map_err(|_| IO)?;
        s.set_read_timeout(Some(DEADLINE)).map_err(|_| IO)?;
        s.set_write_timeout(Some(DEADLINE)).map_err(|_| IO)?;
        Ok(Box::new(s))
    }
    fn exchange(&mut self, b: &[u8], startup: bool) -> R<Rows> {
        let start = Instant::now();
        self.socket.write_all(b).map_err(|_| IO)?;
        let mut auth = !startup;
        let mut rows = vec![];
        let mut budget = MAX + 8192;
        for _ in 0..128 {
            need(start.elapsed() < DEADLINE, "DEADLINE")?;
            let mut header = [0; 5];
            self.socket.read_exact(&mut header).map_err(|_| IO)?;
            let len = u32::from_be_bytes(header[1..].try_into().map_err(|_| BAD)?) as usize;
            need((4..=budget).contains(&len), BAD)?;
            budget -= len;
            let mut payload = vec![0; len - 4];
            self.socket.read_exact(&mut payload).map_err(|_| IO)?;
            match header[0] {
                b'R' => {
                    need(startup && payload == [0; 4], "AUTH_REQUIRED")?;
                    auth = true
                }
                b'E' => return Err(sqlerror(&payload).into()),
                b'D' => rows.push(parse_row(&payload)?),
                b'Z' => {
                    need(auth && matches!(payload.as_slice(), b"I" | b"T"), BAD)?;
                    return Ok(rows);
                }
                b'1' | b'2' | b'S' | b'K' | b'T' | b'n' | b'C' | b'N' => (),
                _ => return Err("UNSUPPORTED_VERSION".into()),
            }
        }
        Err(BAD.into())
    }
    fn query(&mut self, sql: &str, args: &[&str]) -> R<Rows> {
        self.exchange(&frames(sql, args), false)
    }
    fn one(&mut self, sql: &str, args: &[&str]) -> R<Vec<String>> {
        let mut rows = self.query(sql, args)?;
        need(rows.len() == 1, "FENCE_LOST")?;
        rows.pop().ok_or(BAD.into())
    }
    fn commit(&mut self, start: Instant) -> R<()> {
        need(start.elapsed() < DEADLINE, "DEADLINE")?;
        #[cfg(test)]
        if tests::LOSE_COMMIT_ACK.with(|k| {
            let left = k.get();
            k.set(left.saturating_sub(1));
            left == 1
        }) {
            // Fault injection: the server receives COMMIT, the client never
            // reads its answer. The caller must treat the outcome as unknown.
            self.socket
                .write_all(&frames("COMMIT", &[]))
                .map_err(|_| IO)?;
            return Err("ACK_UNKNOWN".into());
        }
        self.query("COMMIT", &[]).map_err(|e| {
            if e == "SERIALIZATION" {
                e
            } else {
                "ACK_UNKNOWN".into()
            }
        })?;
        Ok(())
    }
    fn begin(&mut self) -> R<Instant> {
        let start = Instant::now();
        self.query("BEGIN ISOLATION LEVEL SERIALIZABLE", &[])?;
        Ok(start)
    }
    fn lock(&mut self, name: &str) -> R<()> {
        self.one(
            "SELECT name FROM bc.leases WHERE name=$1 FOR UPDATE",
            &[name],
        )?;
        Ok(())
    }
    fn check(&mut self, l: &Lease) -> R<()> {
        self.lock(&l.name)?;
        self.one("SELECT name FROM bc.leases WHERE name=$1 AND epoch=$2::bigint AND holder=$3 AND desired='active' AND NOT retired AND expires>clock_timestamp()",&[&l.name,&l.epoch,&l.holder])?;
        Ok(())
    }
    fn claim(&mut self, name: &str, owner: &str) -> R<Lease> {
        let start = self.begin()?;
        self.query(
            "INSERT INTO bc.leases(name,authority) VALUES($1,$2) ON CONFLICT(name) DO NOTHING",
            &[name, owner],
        )?;
        self.lock(name)?;
        let holder = hex(&random()?);
        let r=self.one("UPDATE bc.leases SET epoch=epoch+1, holder=$3, expires=clock_timestamp()+interval '30 seconds' WHERE name=$1 AND authority=$2 AND NOT retired AND desired='active' AND expires<=clock_timestamp() RETURNING epoch",&[name,owner,&holder])?;
        self.commit(start)?;
        Ok(Lease {
            name: name.into(),
            epoch: r.first().ok_or(BAD)?.clone(),
            holder,
        })
    }
    fn finish(&mut self, l: &Lease, start: Instant) -> R<()> {
        self.one("UPDATE bc.leases SET expires='-infinity',holder='' WHERE name=$1 AND epoch=$2::bigint AND holder=$3 AND expires>clock_timestamp() RETURNING epoch",&[&l.name,&l.epoch,&l.holder])?;
        self.commit(start)
    }
}
struct Lease {
    name: String,
    epoch: String,
    holder: String,
}
fn writer(root: &Path, alias: &str) -> R<Pg> {
    let mut c = Pg::connect(root, alias, "bc_writer")?;
    let role=c.one("SELECT rolsuper,rolcreatedb,rolcreaterole,rolreplication,rolbypassrls,has_table_privilege(current_user,'bc.revisions','DELETE'),has_table_privilege(current_user,'bc.revisions','UPDATE') FROM pg_roles WHERE rolname=current_user",&[])?;
    need(role == ["f"; 7], "FORBIDDEN")?;
    Ok(c)
}
pub(super) fn probe(root: &Path, alias: &str, name: &str) -> R<()> {
    let mut c = writer(root, alias)?;
    need(
        c.query("SELECT name FROM bc.leases WHERE name=$1", &[name])?
            .is_empty(),
        "DESTINATION_BUSY",
    )
}
fn retry<T>(mut f: impl FnMut() -> R<T>) -> R<T> {
    for attempt in 0..=3 {
        match f() {
            Err(e) if e == "SERIALIZATION" => {
                if attempt == 3 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20 << attempt))
            }
            v => return v,
        }
    }
    Err("BUSY".into())
}
pub(super) fn save(root: &Path, p: &Value) -> R {
    let alias = id(&p["storage"]["active"])?;
    let name = id(&p["id"])?;
    let payload = p.to_string();
    need(payload.len() <= MAX, "QUOTA")?;
    let owner = hex(key(root)?.verifying_key().as_bytes());
    let d = hash(payload.as_bytes());
    let l = retry(|| writer(root, alias)?.claim(name, &owner))?;
    retry(|| {
        let mut c = writer(root, alias)?;
        let start = c.begin()?;
        c.check(&l)?;
        c.query("INSERT INTO bc.revisions(name,digest,body) VALUES($1,$2,$3) ON CONFLICT(name,digest) DO NOTHING",&[name,&d,&payload])?;
        let r = c.one(
            "SELECT body FROM bc.revisions WHERE name=$1 AND digest=$2",
            &[name, &d],
        )?;
        need(r.first() == Some(&payload), BAD)?;
        c.finish(&l, start)
    })?;
    Ok(
        json!({"_postgres":alias,"digest":d,"id":name,"generation":p["generation"],"epoch":l.epoch,"authority":owner}),
    )
}
pub(super) fn load(root: &Path, sel: &Value) -> R {
    let name = id(&sel["id"])?;
    let alias = id(&sel["_postgres"])?;
    let d = sha(&sel["digest"])?;
    let owner = sha(&sel["authority"])?;
    need(
        hex(&read(&root.join(".data/public"), 32)?) == owner,
        "FORBIDDEN",
    )?;
    let mut c = writer(root, alias)?;
    let start = Instant::now();
    c.query("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY", &[])?;
    let r=c.one("SELECT body FROM bc.revisions r JOIN bc.leases l USING(name) WHERE name=$1 AND digest=$2 AND NOT retired AND desired='active' AND authority=$3 AND epoch>=$4::bigint",&[name,d,owner,sel["epoch"].as_str().ok_or(BAD)?])?;
    c.commit(start)?;
    let b = r.first().ok_or(BAD)?.as_bytes();
    need(hash(b) == d, BAD)?;
    let p = canonical(b)?;
    need(
        p["id"] == name && p["generation"] == sel["generation"] && p["storage"]["active"] == alias,
        BAD,
    )?;
    Ok(p)
}
pub(super) fn retire(root: &Path, alias: &str, name: &str) -> R<()> {
    let owner = hex(&read(&root.join(".data/public"), 32)?);
    retry(|| {
        let mut c = writer(root, alias)?;
        let start = c.begin()?;
        c.lock(name)?;
        c.one("UPDATE bc.leases SET retired=true,desired='retired',holder='',expires='-infinity' WHERE name=$1 AND authority=$2 AND expires<=clock_timestamp() RETURNING name",&[name,&owner])?;
        c.commit(start)
    })
}
#[cfg(test)]
mod tests {
    use super::super::tests::{Scratch, fictional};
    use super::*;
    thread_local! {
        /// 0 is off. N loses the answer to the Nth COMMIT from now on this thread.
        pub(super) static LOSE_COMMIT_ACK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    #[test]
    fn frames_are_checked() {
        assert!(parse_row(&[0, 1, 0, 0, 0, 3, 32, 32]).is_err());
        assert_eq!(sqlerror(b"SERROR\0C40001\0"), "SERIALIZATION");
        assert_eq!(sqlerror(b"C42501\0"), "FORBIDDEN");
        assert_eq!(parse_row(&[0, 1, 0, 0, 0, 1, 49]).unwrap(), ["1"]);
    }
    #[test]
    fn serialization_is_bounded_and_an_uncertain_commit_is_never_replayed() {
        let mut attempts = 0;
        let result: R<()> = retry(|| {
            attempts += 1;
            Err("SERIALIZATION".into())
        });
        assert_eq!(attempts, 4);
        assert_eq!(result.unwrap_err(), "BUSY");
        attempts = 0;
        let uncertain: R<()> = retry(|| {
            attempts += 1;
            Err("ACK_UNKNOWN".into())
        });
        assert_eq!(attempts, 1);
        assert_eq!(uncertain.unwrap_err(), "ACK_UNKNOWN");
    }
    #[test]
    #[ignore = "requires a disposable local PostgreSQL test cluster"]
    fn disposable_postgres_roundtrip() {
        let a = Scratch::new();
        let port = std::env::var("BC_PG_DISPOSABLE")
            .unwrap()
            .parse::<u16>()
            .unwrap();
        assert!(matches!(port, 57117 | 57118));
        let file = a.0.join(".data/postgres/lab");
        let cfg = disposable_config(port);
        put(&file, cfg.to_string().as_bytes(), false).unwrap();
        let mut admin = Pg::connect(&a.0, "lab", "agent").unwrap();
        let path = admin.one("SHOW data_directory", &[]).unwrap().remove(0);
        let version = admin.one("SHOW server_version", &[]).unwrap().remove(0);
        verify_transport(&mut admin, &cfg);
        println!("Testing {version} in isolated disposable cluster");
        let marker = Path::new(&path).join("botcore.disposable");
        assert_eq!(
            read(&marker, 128).unwrap(),
            format!("botcore-synthetic-{port}").as_bytes()
        );
        assert!(
            admin
                .query("SELECT nspname FROM pg_namespace WHERE nspname='bc'", &[])
                .unwrap()
                .is_empty()
        );
        for stmt in [
            "CREATE ROLE bc_writer LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION",
            "CREATE ROLE bc_migration LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION",
            "CREATE SCHEMA bc AUTHORIZATION bc_migration",
        ] {
            admin.query(stmt, &[]).unwrap();
        }
        let mut migration = Pg::connect(&a.0, "lab", "bc_migration").unwrap();
        for stmt in [
            "CREATE TABLE bc.leases(name text PRIMARY KEY, authority text NOT NULL, epoch bigint NOT NULL DEFAULT 0 CHECK(epoch>=0), holder text NOT NULL DEFAULT '', expires timestamptz NOT NULL DEFAULT '-infinity', desired text NOT NULL DEFAULT 'active', retired boolean NOT NULL DEFAULT false)",
            "CREATE TABLE bc.revisions(name text REFERENCES bc.leases(name),digest text NOT NULL CHECK(length(digest)=64),body text NOT NULL,PRIMARY KEY(name,digest))",
            "GRANT USAGE ON SCHEMA bc TO bc_writer",
            "GRANT SELECT, INSERT, UPDATE ON bc.leases TO bc_writer",
            "GRANT SELECT, INSERT ON bc.revisions TO bc_writer",
        ] {
            migration.query(stmt, &[]).unwrap();
        }
        assert_eq!(
            writer(&a.0, "lab")
                .unwrap()
                .query("CREATE TABLE bc.unauthorized (n int)", &[])
                .unwrap_err(),
            "FORBIDDEN"
        );
        let mut s = fictional(&a.0);
        let owner = hex(key(&a.0).unwrap().verifying_key().as_bytes());
        let lease = writer(&a.0, "lab").unwrap().claim("race", &owner).unwrap();
        assert!(writer(&a.0, "lab").unwrap().claim("race", &owner).is_err());
        migration
            .query(
                "UPDATE bc.leases SET expires='-infinity' WHERE name='race'",
                &[],
            )
            .unwrap();
        let fresh = writer(&a.0, "lab").unwrap().claim("race", &owner).unwrap();
        assert_eq!((&*lease.epoch, &*fresh.epoch), ("1", "2"));
        let mut stale = writer(&a.0, "lab").unwrap();
        stale.begin().unwrap();
        assert!(stale.check(&lease).is_err());
        drop(stale);
        println!(
            "lease conflict denied, takeover epoch {} -> {}, stale holder denied",
            lease.epoch, fresh.epoch
        );
        handle(
            "storage.bind",
            &json!({"role":"state","profile":"postgres","binding":"lab"}),
            &mut s,
            &a.0,
        )
        .unwrap();
        let first = pin(&mut s, &a.0, None).unwrap();
        let args = json!({"source":"local","target":"lab","snapshot":first["snapshot"],"profile":"postgres","schema":"bc.project/1"});
        s["state"] = json!("Paused");
        assert_eq!(
            handle("storage.migrate", &args, &mut s, &a.0).unwrap_err(),
            "BUSY"
        );
        s["state"] = json!("Stopped");
        handle("storage.migrate", &args, &mut s, &a.0).unwrap();
        let w = json!({"projects":{"P":s}});
        let local = store(&a.0, &w).unwrap();
        assert_eq!(local["projects"]["P"]["_postgres"], "lab");
        assert!(local["projects"]["P"].get("decisions").is_none());
        let mut v = local.clone();
        fetch(&a.0, &mut v).unwrap();
        assert_eq!(v, w);
        let old = &local["projects"]["P"];
        let d = sha(&old["digest"]).unwrap();
        println!("committed PostgreSQL revision {d}, epoch {}", old["epoch"]);
        let mut lost = writer(&a.0, "lab").unwrap();
        let l = lost.claim("lost", &owner).unwrap();
        lost.begin().unwrap();
        lost.check(&l).unwrap();
        lost.query(
            "INSERT INTO bc.revisions(name,digest,body) VALUES($1,$2,$3)",
            &["lost", d, &s.to_string()],
        )
        .unwrap();
        lost.query(
            "UPDATE bc.leases SET expires='-infinity' WHERE name='lost'",
            &[],
        )
        .unwrap();
        lost.socket.write_all(&frames("COMMIT", &[])).unwrap();
        drop(lost);
        let mut found = false;
        for _ in 0..100 {
            if writer(&a.0, "lab")
                .unwrap()
                .query(
                    "SELECT digest FROM bc.revisions WHERE name=$1 AND digest=$2",
                    &["lost", d],
                )
                .unwrap()
                .len()
                == 1
            {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10))
        }
        assert!(found, "server did not commit before disconnect");
        println!("dropped commit response, immutable database lookup confirmed one exact digest");
        let c = crate::domain::scenario("C").unwrap();
        assert_eq!(
            crate::domain::capture(&mut s, "again", c.clone(), &digest(&c)).unwrap()["disposition"],
            "duplicate"
        );
        for alias in ["E", "H"] {
            let row = crate::domain::scenario(alias).unwrap();
            crate::domain::capture(&mut s, alias, row.clone(), &digest(&row)).unwrap();
        }
        crate::domain::decide(&mut s, 9).unwrap();
        s["seq"] = json!(7);
        let mut reload = store(&a.0, &json!({"projects":{"P":s}})).unwrap();
        committed(&a.0, &reload).unwrap();
        fetch(&a.0, &mut reload).unwrap();
        assert_eq!(reload["projects"]["P"], s);
        let after = pin(&mut s, &a.0, None).unwrap();
        handle("storage.migrate",&json!({"source":"lab","target":"local","snapshot":after["snapshot"],"profile":"local","schema":"bc.state/1"}),&mut s,&a.0).unwrap();
        let mut back = store(&a.0, &json!({"projects":{"P":s}})).unwrap();
        committed(&a.0, &back).unwrap();
        assert!(load(&a.0, old).is_err());
        assert!(writer(&a.0, "lab").unwrap().claim("P", &owner).is_err());
        fs::remove_file(&file).unwrap();
        fetch(&a.0, &mut back).unwrap();
        assert_eq!(back["projects"]["P"]["generation"], 3);
        assert_eq!(
            back["projects"]["P"]["decisions"]["d-8"]["verdict"],
            "REVIEW"
        );
        assert_eq!(back["projects"]["P"]["decisions"]["d-9"]["verdict"], "YES");
        println!(
            "migrated local -> database -> local, generations 1 -> 2 -> 3; duplicate C, corrected E, retirement and independent return verified"
        );
    }

    /// Idempotent provisioning for a disposable cluster that may already hold
    /// the roles and schema from an earlier test. Never used outside tests.
    fn provision(root: &Path) -> (Pg, String) {
        let mut admin = Pg::connect(root, "lab", "agent").unwrap();
        let path = admin.one("SHOW data_directory", &[]).unwrap().remove(0);
        let version = admin.one("SHOW server_version", &[]).unwrap().remove(0);
        let port = std::env::var("BC_PG_DISPOSABLE").unwrap();
        assert_eq!(
            read(&Path::new(&path).join("botcore.disposable"), 128).unwrap(),
            format!("botcore-synthetic-{port}").as_bytes()
        );
        for role in ["bc_writer", "bc_migration"] {
            if admin
                .query("SELECT 1 FROM pg_roles WHERE rolname=$1", &[role])
                .unwrap()
                .is_empty()
            {
                admin.query(&format!("CREATE ROLE {role} LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION"), &[]).unwrap();
            }
        }
        if admin
            .query("SELECT 1 FROM pg_namespace WHERE nspname='bc'", &[])
            .unwrap()
            .is_empty()
        {
            admin
                .query("CREATE SCHEMA bc AUTHORIZATION bc_migration", &[])
                .unwrap();
            let mut m = Pg::connect(root, "lab", "bc_migration").unwrap();
            for stmt in [
                "CREATE TABLE bc.leases(name text PRIMARY KEY, authority text NOT NULL, epoch bigint NOT NULL DEFAULT 0 CHECK(epoch>=0), holder text NOT NULL DEFAULT '', expires timestamptz NOT NULL DEFAULT '-infinity', desired text NOT NULL DEFAULT 'active', retired boolean NOT NULL DEFAULT false)",
                "CREATE TABLE bc.revisions(name text REFERENCES bc.leases(name),digest text NOT NULL CHECK(length(digest)=64),body text NOT NULL,PRIMARY KEY(name,digest))",
                "GRANT USAGE ON SCHEMA bc TO bc_writer",
                "GRANT SELECT, INSERT, UPDATE ON bc.leases TO bc_writer",
                "GRANT SELECT, INSERT ON bc.revisions TO bc_writer",
            ] {
                m.query(stmt, &[]).unwrap();
            }
        }
        (admin, version)
    }
    fn disposable_config(port: u16) -> Value {
        assert!(matches!(port, 57117 | 57118));
        if let Some(dir) = std::env::var_os("BC_PG_SOCKET_DIR") {
            let socket = PathBuf::from(dir).join(format!(".s.PGSQL.{port}"));
            json!({"database":"postgres","socket":socket})
        } else {
            json!({"database":"postgres","disposable_port":port})
        }
    }
    fn verify_transport(admin: &mut Pg, cfg: &Value) {
        let actual = admin
            .one(
                "SELECT inet_client_addr() IS NULL, current_setting('port')",
                &[],
            )
            .unwrap();
        let via_socket = cfg["socket"].is_string();
        assert_eq!(actual[0], if via_socket { "t" } else { "f" });
        assert_eq!(actual[1], std::env::var("BC_PG_DISPOSABLE").unwrap());
        println!(
            "server confirms Unix socket = {via_socket}, port {}",
            actual[1]
        );
    }
    fn lab(root: &Path, port: &str) -> PathBuf {
        let file = root.join(".data/postgres/lab");
        put(
            &file,
            disposable_config(port.parse().unwrap())
                .to_string()
                .as_bytes(),
            true,
        )
        .unwrap();
        file
    }
    /// Business meaning only: the generation, storage selector, lake cursor
    /// and snapshot index are host-local and change on every cutover.
    fn semantic(s: &Value) -> (String, Value) {
        let (mut v, _) = portable(s).unwrap();
        for k in ["generation", "lake_head", "snapshots", "storage"] {
            v.as_object_mut().unwrap().remove(k);
        }
        let mut counts = json!({});
        for (k, x) in v.as_object().unwrap() {
            counts[k] = json!(match x {
                Value::Array(a) => a.len(),
                Value::Object(m) => m.len(),
                _ => 1,
            });
        }
        (digest(&v), counts)
    }
    fn commit_row(s: &mut Value, op: &str) {
        let mut row = json!({"seq":s["seq"],"previous":s["head"],"recorded_at":now(),"op":op});
        row["digest"] = json!(digest(&row));
        s["head"] = row["digest"].clone();
        s["commits"].as_array_mut().unwrap().push(row);
        s["seq"] = json!(n(&s["seq"]) + 1);
    }

    #[test]
    #[ignore = "requires a disposable local PostgreSQL test cluster"]
    fn disposable_two_way_portability() {
        let port = std::env::var("BC_PG_DISPOSABLE").unwrap();
        assert!(matches!(port.as_str(), "57117" | "57118"));
        let a = Scratch::new();
        let file = lab(&a.0, &port);
        let (mut admin, version) = provision(&a.0);
        verify_transport(&mut admin, &disposable_config(port.parse().unwrap()));
        println!("server {version} in isolated disposable cluster");
        // A unique project name keeps repeated runs on one cluster independent.
        let name = format!("W3-{}", hex(&random().unwrap()[..4]));
        let mut s = fictional(&a.0);
        fs::rename(a.0.join("projects/P"), a.0.join("projects").join(&name)).unwrap();
        s["id"] = json!(name);
        // Evidence chain: adapters, a retraction and a field the owner withdrew from transfer.
        let filled = chain::backfill(&mut s).unwrap();
        let w = chain::withdraw(&mut s, &json!({"target":"obs-HarborDesk-F-1","purposes":["transfer"],"reason":"owner withdrew transfer"})).unwrap();
        commit_row(&mut s, "ledger.withdraw");
        println!(
            "ledger appended {} records, withdrawal {}",
            filled["appended"], w["withdrawal"]
        );
        let (root_before, counts_before) = semantic(&s);
        // 1. Active snapshot: a consistent point-in-time copy, never a cutover basis.
        s["state"] = json!("Running");
        s["desired"] = json!("Running");
        let active = handle(
            "snapshot.create",
            &json!({"purpose":"practice"}),
            &mut s,
            &a.0,
        )
        .unwrap();
        handle(
            "snapshot.verify",
            &json!({"snapshot":active["snapshot"],"depth":"semantic"}),
            &mut s,
            &a.0,
        )
        .unwrap();
        s["state"] = json!("Stopped");
        s["desired"] = json!("Stopped");
        handle(
            "storage.bind",
            &json!({"role":"state","profile":"postgres","binding":"lab"}),
            &mut s,
            &a.0,
        )
        .unwrap();
        let from_active = json!({"source":"local","target":"lab","snapshot":active["snapshot"],"profile":"postgres","schema":"bc.project/1"});
        assert_eq!(
            handle("storage.migrate", &from_active, &mut s.clone(), &a.0).unwrap_err(),
            "STALE_REV"
        );
        println!(
            "active snapshot {} verified, refused as a cutover basis: STALE_REV",
            active["snapshot"]
        );
        // 2. Cutover from a stopped snapshot.
        let stopped = handle(
            "snapshot.create",
            &json!({"purpose":"practice"}),
            &mut s,
            &a.0,
        )
        .unwrap();
        assert!(
            stopped["excluded"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x == "no-transfer-obs-HarborDesk-F-1")
        );
        let committed_local = s.clone();
        let args = json!({"source":"local","target":"lab","snapshot":stopped["snapshot"],"profile":"postgres","schema":"bc.project/1"});
        handle("storage.migrate", &args, &mut s, &a.0).unwrap();
        // 3. Interrupted import, case one: the database is unreachable. The
        //    redb transaction never commits, so the committed local state stays authoritative.
        let gone = a.0.join("gone/.s.PGSQL.5432");
        put(
            &file,
            json!({"database":"postgres","socket":gone})
                .to_string()
                .as_bytes(),
            true,
        )
        .unwrap();
        let refused = store(&a.0, &json!({"projects":{name.clone():s.clone()}})).unwrap_err();
        assert_eq!(refused, "STORE_UNAVAILABLE");
        assert_eq!(committed_local["storage"]["active"], Value::Null);
        println!("unreachable store: {refused}; committed selector still local");
        lab(&a.0, &port);
        // Case two: the lease claim's COMMIT answer is lost. The unknown
        // holder keeps the fence until its 30 second lease expires: a retry
        // is refused, never admitted as a second writer.
        let probe = format!("{name}-claim");
        let owner = hex(key(&a.0).unwrap().verifying_key().as_bytes());
        LOSE_COMMIT_ACK.set(1);
        assert_eq!(
            writer(&a.0, "lab")
                .unwrap()
                .claim(&probe, &owner)
                .err()
                .as_deref(),
            Some("ACK_UNKNOWN")
        );
        let mut fenced = false;
        for _ in 0..100 {
            if writer(&a.0, "lab").unwrap().claim(&probe, &owner).is_err()
                && admin
                    .query(
                        "SELECT epoch FROM bc.leases WHERE name=$1 AND expires>clock_timestamp()",
                        &[&probe],
                    )
                    .unwrap()
                    .len()
                    == 1
            {
                fenced = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(fenced, "a lost claim answer must leave the lease fenced");
        // Case three: the revision COMMIT reaches the server, its answer is lost.
        LOSE_COMMIT_ACK.set(2);
        assert_eq!(
            store(&a.0, &json!({"projects":{name.clone():s.clone()}})).unwrap_err(),
            "ACK_UNKNOWN"
        );
        let mut rows = vec![];
        for _ in 0..100 {
            rows = admin
                .query("SELECT digest FROM bc.revisions WHERE name=$1", &[&name])
                .unwrap();
            if !rows.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            rows.len(),
            1,
            "the lost acknowledgement committed exactly one revision"
        );
        // The retry finds the same immutable revision and adds none.
        let local = store(&a.0, &json!({"projects":{name.clone():s.clone()}})).unwrap();
        assert_eq!(
            admin
                .query("SELECT digest FROM bc.revisions WHERE name=$1", &[&name])
                .unwrap(),
            rows
        );
        assert_eq!(local["projects"][&name]["_postgres"], "lab");
        assert!(local["projects"][&name].get("ledger").is_none());
        println!(
            "interrupted import: unreachable store refused, lost COMMIT answer resolved by lookup, 1 revision"
        );
        let mut back = local.clone();
        fetch(&a.0, &mut back).unwrap();
        assert_eq!(back["projects"][&name], s);
        // 4. A second writer is refused: another owner, and a live lease.
        let b = Scratch::new();
        lab(&b.0, &port);
        assert!(
            save(&b.0, &s).is_err(),
            "another owner cannot write this project"
        );
        let owner = hex(key(&a.0).unwrap().verifying_key().as_bytes());
        let held = writer(&a.0, "lab").unwrap().claim(&name, &owner).unwrap();
        assert!(writer(&a.0, "lab").unwrap().claim(&name, &owner).is_err());
        assert!(
            save(&a.0, &s).is_err(),
            "a second writer is fenced while the lease is held"
        );
        let mut c = writer(&a.0, "lab").unwrap();
        let t = c.begin().unwrap();
        c.finish(&held, t).unwrap();
        println!(
            "second writer refused: foreign owner and live lease epoch {}",
            held.epoch
        );
        // 5. Back to local from a fresh snapshot of the database-backed project.
        let after = handle(
            "snapshot.create",
            &json!({"purpose":"practice"}),
            &mut s,
            &a.0,
        )
        .unwrap();
        assert_eq!(after["excluded"], stopped["excluded"]);
        handle("storage.migrate", &json!({"source":"lab","target":"local","snapshot":after["snapshot"],"profile":"local","schema":"bc.state/1"}), &mut s, &a.0).unwrap();
        let mut home = store(&a.0, &json!({"projects":{name.clone():s.clone()}})).unwrap();
        committed(&a.0, &home).unwrap();
        fetch(&a.0, &mut home).unwrap();
        let p = &home["projects"][&name];
        assert_eq!(p["generation"], 3);
        assert!(
            load(&a.0, &local["projects"][&name]).is_err(),
            "the retired database copy cannot be reopened"
        );
        let (root_after, counts_after) = semantic(p);
        assert_eq!(counts_after, counts_before);
        assert_eq!(root_after, root_before);
        assert_eq!(
            chain::index_digest(p).unwrap(),
            chain::index_digest(&committed_local).unwrap()
        );
        let wd = chain::query(p, &json!({"kind":"as_of","actor":"owner","project":name,"purpose":"transfer","cutoff":"2026-01-01T00:59:00.000000Z"})).unwrap();
        assert_eq!(wd["excluded"]["withdrawn"], 1);
        assert_eq!(
            chain::query(p, &json!({"kind":"known_at","id":"obs-HarborDesk-F-1","at":"2026-01-01T00:59:00.000000Z","purpose":"transfer"})).unwrap_err(),
            "RIGHTS_HELD"
        );
        println!(
            "local -> PostgreSQL {version} -> local: generations 1 -> 2 -> 3, semantic root {root_after}, counts {counts_after}, snapshot roots {} / {} / {}",
            active["state_root"], stopped["state_root"], after["state_root"]
        );
        fs::remove_file(&file).ok();
        drop(admin);
    }
}
