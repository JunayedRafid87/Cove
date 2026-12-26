fn main() {
    let names = ["device_to_device_messages", "offline_wire_formats", "securegcm", "securemessage", "ukey", "wire_format"];
    let files: Vec<String> = names.iter().map(|n| format!("proto/{n}.proto")).collect();
    println!("cargo:rerun-if-changed=proto");
    let set = protox::compile(&files, ["proto"]).expect("the message formats can be read");
    prost_build::Config::new().compile_fds(set).expect("the message formats become code");
}
