use std::ffi::c_void;
use std::io::Read;

const KCC_ENCRYPT: u32 = 0;
const KCC_DECRYPT: u32 = 1;
const KCC_ALGORITHM_AES: u32 = 0;
const KCC_OPTION_PKCS7_PADDING: u32 = 1;
const BLOCK: usize = 16;

unsafe extern "C" {
    fn CCCrypt(
        op: u32,
        alg: u32,
        options: u32,
        key: *const c_void,
        key_len: usize,
        iv: *const c_void,
        data_in: *const c_void,
        data_in_len: usize,
        data_out: *mut c_void,
        data_out_avail: usize,
        data_out_moved: *mut usize,
    ) -> i32;
}

fn random_iv() -> [u8; BLOCK] {
    let mut iv = [0u8; BLOCK];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut iv);
    }
    iv
}

fn run(op: u32, key: &[u8; 32], iv: &[u8; BLOCK], input: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0u8; input.len() + BLOCK];
    let mut moved = 0usize;
    let status = unsafe {
        CCCrypt(
            op,
            KCC_ALGORITHM_AES,
            KCC_OPTION_PKCS7_PADDING,
            key.as_ptr() as *const c_void,
            key.len(),
            iv.as_ptr() as *const c_void,
            input.as_ptr() as *const c_void,
            input.len(),
            out.as_mut_ptr() as *mut c_void,
            out.len(),
            &mut moved,
        )
    };
    if status != 0 {
        return None;
    }
    out.truncate(moved);
    Some(out)
}

pub fn encrypt(key: &[u8; 32], plain: &[u8]) -> Option<Vec<u8>> {
    let iv = random_iv();
    let cipher = run(KCC_ENCRYPT, key, &iv, plain)?;
    let mut blob = Vec::with_capacity(BLOCK + cipher.len());
    blob.extend_from_slice(&iv);
    blob.extend_from_slice(&cipher);
    Some(blob)
}

pub fn decrypt(key: &[u8; 32], blob: &[u8]) -> Option<Vec<u8>> {
    if blob.len() < BLOCK {
        return None;
    }
    let mut iv = [0u8; BLOCK];
    iv.copy_from_slice(&blob[..BLOCK]);
    run(KCC_DECRYPT, key, &iv, &blob[BLOCK..])
}
