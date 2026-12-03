use std::{env, ffi::CString, fs, path::PathBuf};
use windows::{
    Win32::Graphics::Direct3D::{
        Fxc::{D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile},
        ID3DBlob, ID3DInclude,
    },
    core::PCSTR,
};

fn compile_shader(source_path: &str, entry: &str, target: &str, out_path: &PathBuf) {
    let source = fs::read(source_path)
        .unwrap_or_else(|e| panic!("failed to read HLSL shader {source_path}: {e}"));
    let c_name = CString::new(source_path).unwrap();
    let c_entry = CString::new(entry).unwrap();
    let c_target = CString::new(target).unwrap();

    let mut code: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::from_raw(c_name.as_ptr().cast()),
            None,
            None::<&ID3DInclude>,
            PCSTR::from_raw(c_entry.as_ptr().cast()),
            PCSTR::from_raw(c_target.as_ptr().cast()),
            D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut err),
        )
    };

    if let Err(e) = result {
        let msg = err
            .as_ref()
            .map(|blob| unsafe {
                let ptr = blob.GetBufferPointer().cast::<u8>();
                let len = blob.GetBufferSize();
                String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
            })
            .unwrap_or_default();
        panic!("D3DCompile failed for {source_path} ({entry} @ {target}): {e}\n{msg}");
    }

    let blob = code.expect("D3DCompile succeeded without output blob");
    let bytes = unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
    };
    fs::write(out_path, bytes)
        .unwrap_or_else(|e| panic!("failed to write compiled shader {}: {e}", out_path.display()));
}

fn main() {
    println!("cargo:rerun-if-changed=src/app/render/bubble.hlsl");
    println!("cargo:rerun-if-changed=src/app/render/text.hlsl");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    compile_shader(
        "src/app/render/bubble.hlsl",
        "vs",
        "vs_5_0",
        &out_dir.join("bubble_vs.cso"),
    );
    compile_shader(
        "src/app/render/bubble.hlsl",
        "fs",
        "ps_5_0",
        &out_dir.join("bubble_ps.cso"),
    );
    compile_shader(
        "src/app/render/text.hlsl",
        "vs",
        "vs_5_0",
        &out_dir.join("text_vs.cso"),
    );
    compile_shader(
        "src/app/render/text.hlsl",
        "fs",
        "ps_5_0",
        &out_dir.join("text_ps.cso"),
    );
}
