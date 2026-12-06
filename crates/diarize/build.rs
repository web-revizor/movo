// sherpa-onnx's DLL is delay-loaded so `Diarizer::new` can load it (and its onnxruntime.dll) by full path first:
// Windows has its own older onnxruntime.dll in System32, which the normal search finds before PATH, and test
// binaries do not sit next to the copied DLLs. Binaries of other crates that link this one repeat these two lines.
fn main() {
    println!("cargo:rustc-link-arg=/DELAYLOAD:sherpa-onnx-c-api.dll");
    println!("cargo:rustc-link-arg=delayimp.lib");
}
