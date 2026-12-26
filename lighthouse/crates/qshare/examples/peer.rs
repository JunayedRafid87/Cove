//! One side by hand, to try it against other programs: `peer recv DIR`, `peer send ADDR FILE..` or `peer look`.
use lh_qshare::*;
use std::sync::{mpsc, Arc, Mutex, OnceLock};

struct Ear(Mutex<mpsc::Sender<bool>>, OnceLock<(Arc<Quick>, std::path::PathBuf)>);
impl Listener for Ear {
    fn peers(&self, p: Vec<Peer>) {
        println!("near {p:?}");
    }
    fn offer(&self, o: Offer) {
        println!("ask {o:?}");
        let (q, dir) = self.1.get().unwrap();
        q.accept(o.transfer, dir.clone());
    }
    fn asked(&self, _: u64, code: String) {
        println!("asked, code {code}");
    }
    fn finished(&self, _: u64, o: Outcome) {
        println!("end {o:?}");
        let _ = self.0.lock().unwrap().send(o.ok);
    }
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (tx, rx) = mpsc::channel();
    let ear = Arc::new(Ear(Mutex::new(tx), OnceLock::new()));
    let q = Arc::new(Quick::start("Cove", a[0] != "send", ear.clone()).unwrap());
    println!("port {}", q.port());
    let _ = ear.1.set((q.clone(), a.get(1).cloned().unwrap_or_default().into()));
    if a[0] == "send" {
        q.send_to("x".into(), vec![a[1].parse().unwrap()], a[2..].to_vec());
    }
    let ok = rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap_or(false);
    std::process::exit(!ok as i32);
}
