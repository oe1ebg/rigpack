//! A prepared read whose enter answer is lost (SPEC R8.10, R10.23), through the CLI: the leave frame is sent once, the
//! run reports the timeout of the enter step with its exit code, and no backup is saved. No synthetic pack declares an
//! enter step on its prepared read, so the pack here is toyclone with one: the ident request enters, the variant
//! query leaves, and the answers are made up.

use std::sync::OnceLock;

use serde_json::{json, Value};

use rigpack_cli::{Product, RadioEntry};
use rigpack_io::Transcript;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{TcPrepared, VARIANT_QUERY};
use rigpack_proto::{
    AnswerError, ApprovedImage, DriverPack, GatePack, GatePath, Identity, Machine, ModelAccess,
    PreparedHooks, PreparedRead, ProtoError, Protocol, Refinement, Resolver, Session,
};
use rigpack_spec::schema::validate_def;
use rigpack_spec::Region;

use crate::common::{Dir, Rig, KIT};

const ENTER: &[u8] = b"TC?\r\n";
const LEFT: &[u8] = b"TCOUT\r\n";

struct Hooks;

impl PreparedHooks for Hooks {
    fn prepare_frame(&self) -> Vec<u8> {
        TcPrepared.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        TcPrepared.block_frame(address, length)
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.block_answer(a, l, frame)
    }
    fn enter_frame(&self) -> Option<Vec<u8>> {
        Some(ENTER.to_vec())
    }
    fn enter_answer(&self, _frame: &[u8]) -> Result<(), AnswerError> {
        Ok(())
    }
    fn leave_frame(&self) -> Option<Vec<u8>> {
        Some(VARIANT_QUERY.to_vec())
    }
    fn leave_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        (frame == LEFT).then_some(()).ok_or(AnswerError::Unexpected)
    }
}

struct Moded;

impl GatePack for Moded {
    const ID: &'static str = TcGate::ID;
    const PROTOCOL: &'static str = TcGate::PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
}

impl DriverPack for Moded {
    fn model_access(model: &str) -> ModelAccess {
        TcGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TcGate as DriverPack>::spec()
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TcGate::identity(image)
    }
    fn read_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::read_machine(i)
    }
    fn write_machine(i: &Identity, image: ApprovedImage) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::write_machine(i, image)
    }
    fn session(i: &Identity) -> Session<'_> {
        TcGate::session(i)
    }
    fn regions(i: &Identity) -> &'static [Region] {
        TcGate::regions(i)
    }
    fn prepared_machine(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        static P: OnceLock<Protocol> = OnceLock::new();
        let p = P.get_or_init(|| {
            let mut v: Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
            v["schema_version"] = json!("1.1.0");
            v["prepared_read"]["enter_step"] = json!("ident");
            v["prepared_read"]["leave_step"] = json!("variant");
            Protocol::from_value(&v).unwrap()
        });
        PreparedRead::read(p, Hooks).map(|m| Box::new(m) as _)
    }
}

static RADIOS: [RadioEntry; 1] = [RadioEntry::of::<Moded>(
    rigpack_pack_toyclone::driver::expected_identity,
)];

static PRODUCT: Product = Product {
    name: "moded",
    version: "0",
    about: "A product whose prepared read has an enter step",
    kit: &KIT,
    extensions: &[],
    radios: &RADIOS,
};

#[test]
fn a_lost_enter_answer_sends_the_leave_frame_once_and_reports_the_timeout() {
    let session = Transcript::from_json(&json!({
        "schema_version": "1.0.0",
        "events": [
            {"control": {"kind": "line", "rate": 19200, "data_bits": 8, "parity": "even", "stop_bits": 1}},
            {"send": "54433f0d0a"},
            {"tick": 500},
            {"send": "54435641523f0d0a"},
            {"at": 520, "recv": "54434f55540d0a"}
        ]
    }))
    .unwrap();
    for mode in ["prepared", "prepared-announced"] {
        let rig = Rig::new(vec![session.clone()], vec![]);
        let d = Dir::new(&format!("lost-enter-{mode}"));
        let bk = d.path("bk");
        std::fs::create_dir(&bk).unwrap();
        let args = format!(
            "moded read --json --port p --radio toyclone --model TC1A --mode {mode} --backup-dir"
        );
        let mut args: Vec<String> = args.split(' ').map(str::to_string).collect();
        args.extend([bk.clone(), "-o".to_string(), d.path("img")]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = rigpack_cli::run_with(&PRODUCT, &args, &mut rig.io(), &mut out, &mut err);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(code, 1, "{mode}: {text}{}", String::from_utf8_lossy(&err));
        let v: Value = serde_json::from_str(&text).unwrap();
        validate_def("machine_results.schema.json", "driver_error", &v, mode).unwrap();
        assert_eq!(v["code"], "machine-failed", "{v}");
        assert_eq!(v["leave"], "answered", "{v}");
        let message = v["message"].as_str().unwrap();
        assert!(message.contains("timeout in step ident"), "{v}");
        // the enter frame, then one leave frame, both on the read path; no second enter, no prepare, no block
        let want = [ENTER, VARIANT_QUERY].map(|f| (GatePath::Read, f.to_vec()));
        assert_eq!(rig.sent(), want, "{mode}");
        assert_eq!(rig.opens(), 1, "{mode}");
        assert!(!d.has("img"), "{mode}");
        assert_eq!(std::fs::read_dir(&bk).unwrap().count(), 0, "{mode}");
    }
}
