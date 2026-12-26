//! Authenticode through WinVerifyTrust, then the signer and version resource of the same held
//! file.

use std::ffi::{CStr, c_void};
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    CERT_E_REVOCATION_FAILURE, CRYPT_E_NO_REVOCATION_CHECK, CRYPT_E_REVOCATION_OFFLINE,
};
use windows_sys::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG, CERT_NAME_RDN_TYPE,
    CERT_NAME_STR_REVERSE_FLAG, CERT_X500_NAME_STR, CTL_USAGE, CertGetEnhancedKeyUsage,
    CertGetNameStringW, szOID_RFC3161_counterSign, szOID_RSA_counterSign,
};
use windows_sys::Win32::Security::WinTrust::{
    CRYPT_PROVIDER_SGNR, SGNR_TYPE_TIMESTAMP, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA,
    WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_DISABLE_MD2_MD4,
    WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT, WTD_REVOKE_WHOLECHAIN, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTD_UICONTEXT_INSTALL, WTHelperGetProvSignerFromChain,
    WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

use super::Signed;
use crate::Problem;

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

pub fn signed(file: &File, path: &Path) -> Result<Signed, Problem> {
    let name = wide(path);
    let (subject, identities) = signer(file, &name)?;
    let info = Resource::read(&name).ok_or(Problem::Untrusted)?;
    Ok(Signed {
        subject,
        identities,
        product: info.text("ProductName"),
        version: info.text("ProductVersion"),
        file_name: info.text("OriginalFilename"),
    })
}

/// The subject and extended key usages of the certificate Windows verified the file with. A
/// signature without a good RFC 3161 timestamp is refused.
fn signer(file: &File, name: &[u16]) -> Result<(String, Vec<String>), Problem> {
    let mut setup = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: name.as_ptr(),
        hFile: file.as_raw_handle(),
        pgKnownSubject: null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: null_mut(),
        pSIPClientData: null_mut(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut setup },
        dwStateAction: WTD_STATEACTION_VERIFY,
        hWVTStateData: null_mut(),
        pwszURLReference: null_mut(),
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
        dwUIContext: WTD_UICONTEXT_INSTALL,
        pSignatureSettings: null_mut(),
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `data` and everything it points to outlive both calls. The state opened by VERIFY
    // is read only when the check passed and always released by CLOSE.
    unsafe {
        let verdict = WinVerifyTrust(null_mut(), &mut action, (&raw mut data).cast());
        let found = if verdict == 0 {
            verified_signer(data.hWVTStateData).ok_or(Problem::Untrusted)
        } else if [
            CERT_E_REVOCATION_FAILURE,
            CRYPT_E_NO_REVOCATION_CHECK,
            CRYPT_E_REVOCATION_OFFLINE,
        ]
        .contains(&verdict)
        {
            Err(Problem::Unconfirmed)
        } else {
            Err(Problem::Untrusted)
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(null_mut(), &mut action, (&raw mut data).cast());
        found
    }
}

/// # Safety
/// `state` is the state of a WinVerifyTrust call that hasn't been closed.
unsafe fn verified_signer(state: *mut c_void) -> Option<(String, Vec<String>)> {
    // SAFETY: `state` is a live WinVerifyTrust state per the function contract; the provider and
    // signer pointers returned by WTHelper belong to it until that state is closed.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0).as_ref()?;
        let stamp = WTHelperGetProvSignerFromChain(provider, 0, 1, 0).as_ref()?;
        if signer.csCertChain == 0 || !timestamped(signer, stamp) {
            return None;
        }
        let certificate = signer.pasCertChain.as_ref()?.pCert;
        if certificate.is_null() {
            return None;
        }
        Some((subject(certificate)?, key_usages(certificate)))
    }
}

/// Whether the signature carries one RFC 3161 timestamp and no older kind, and `stamp`, the
/// timestamp Windows checked with it, was found good.
///
/// # Safety
/// `signer` belongs to a WinVerifyTrust state that hasn't been closed.
unsafe fn timestamped(signer: &CRYPT_PROVIDER_SGNR, stamp: &CRYPT_PROVIDER_SGNR) -> bool {
    // SAFETY: the attribute list and its names live as long as the state.
    let kinds: Vec<&CStr> = unsafe {
        let Some(info) = signer.psSigner.as_ref() else {
            return false;
        };
        (0..info.UnauthAttrs.cAttr as usize)
            .map(|i| CStr::from_ptr((*info.UnauthAttrs.rgAttr.add(i)).pszObjId.cast()))
            .collect()
    };
    let count = |kind: *const u8| {
        // SAFETY: `kind` is one of the two zero-terminated names passed below.
        let kind = unsafe { CStr::from_ptr(kind.cast()) };
        kinds.iter().filter(|k| **k == kind).count()
    };
    count(szOID_RFC3161_counterSign) == 1
        && count(szOID_RSA_counterSign) == 0
        && stamp.dwSignerType == SGNR_TYPE_TIMESTAMP
        && stamp.dwError == 0
        && stamp.csCertChain > 0
}

/// # Safety
/// `certificate` is a live certificate context.
unsafe fn subject(certificate: *const CERT_CONTEXT) -> Option<String> {
    // The order and form .NET and PowerShell print a certificate's subject in.
    let form = CERT_X500_NAME_STR | CERT_NAME_STR_REVERSE_FLAG;
    let mut text = [0u16; 1024];
    // SAFETY: the buffer's own length is passed, and `form` outlives the call.
    let n = unsafe {
        CertGetNameStringW(
            certificate,
            CERT_NAME_RDN_TYPE,
            0,
            (&raw const form).cast(),
            text.as_mut_ptr(),
            text.len() as u32,
        )
    } as usize;
    // The count includes the end mark; a full buffer may have been cut short.
    (n > 1 && n < text.len())
        .then(|| String::from_utf16(&text[..n - 1]).ok())
        .flatten()
}

/// # Safety
/// `certificate` is a live certificate context.
unsafe fn key_usages(certificate: *const CERT_CONTEXT) -> Vec<String> {
    let flags = CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG;
    let mut bytes = 0;
    // SAFETY: the first call only asks for the size; the second gets an aligned buffer of at
    // least that size, and the strings it points to live inside the buffer.
    unsafe {
        if CertGetEnhancedKeyUsage(certificate, flags, null_mut(), &mut bytes) == 0 {
            return Vec::new();
        }
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8).max(2)];
        let usage: *mut CTL_USAGE = buffer.as_mut_ptr().cast();
        if CertGetEnhancedKeyUsage(certificate, flags, usage, &mut bytes) == 0 {
            return Vec::new();
        }
        (0..(*usage).cUsageIdentifier as usize)
            .map(|i| {
                let id = *(*usage).rgpszUsageIdentifier.add(i);
                CStr::from_ptr(id.cast()).to_string_lossy().into_owned()
            })
            .collect()
    }
}

/// The file's version resource.
struct Resource {
    block: Vec<u32>,
    language: String,
}

impl Resource {
    fn read(name: &[u16]) -> Option<Self> {
        // SAFETY: `name` ends in a zero, and the block is as large as the size passed.
        let block = unsafe {
            let size = GetFileVersionInfoSizeW(name.as_ptr(), null_mut());
            let mut block = vec![0u32; (size as usize).div_ceil(4)];
            if size == 0
                || GetFileVersionInfoW(name.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0
            {
                return None;
            }
            block
        };
        let mut found = Resource {
            block,
            language: String::new(),
        };
        let (at, bytes) = found.query("\\VarFileInfo\\Translation")?;
        if bytes < 4 {
            return None;
        }
        // SAFETY: the value holds at least one language and code page pair.
        let [language, page] = unsafe { at.cast::<[u16; 2]>().read_unaligned() };
        found.language = format!("{language:04x}{page:04x}");
        Some(found)
    }

    fn query(&self, path: &str) -> Option<(*const c_void, u32)> {
        let path = wide(path);
        let (mut at, mut size) = (null_mut(), 0);
        // SAFETY: the block came from GetFileVersionInfoW; the result points inside it.
        let ok = unsafe {
            VerQueryValueW(
                self.block.as_ptr().cast(),
                path.as_ptr(),
                &mut at,
                &mut size,
            )
        };
        (ok != 0 && !at.is_null() && size > 0).then_some((at.cast_const(), size))
    }

    /// One of the resource's strings, or nothing, which matches no version.
    fn text(&self, name: &str) -> String {
        let Some((at, units)) = self.query(&format!("\\StringFileInfo\\{}\\{name}", self.language))
        else {
            return String::new();
        };
        // SAFETY: for strings the size counts UTF-16 units inside the block.
        let text: Vec<u16> = (0..units as usize)
            .map(|i| unsafe { at.cast::<u16>().add(i).read_unaligned() })
            .take_while(|&u| u != 0)
            .collect();
        // Inno Setup pads its version strings with spaces.
        String::from_utf16_lossy(&text).trim_end().to_owned()
    }
}
