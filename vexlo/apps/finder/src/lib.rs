//! Finding a sibling project's shared library (ADS, VarLed) without being told where it is.
//!
//! Order: the environment variable (if set, *only* that: an explicit choice is never silently replaced), a copy next to
//! the program, `<ancestor>/<project>/build/...` for the folders around the current directory and the program, then
//! `Documents/<project>` and `Documents/*/<project>`, and last the bare file name for the system's own search.
//!
//! Loading a library runs its code, so the search is deliberately narrow: only folders named like the project, and
//! never the filesystem or drive root or anything above the home folder (on Windows any user may create `C:\ads`).
use std::path::{Path, PathBuf};

/// How many folders up from the current directory or the program are searched.
const MAX_UP: usize = 6;

/// What to look for.
pub struct Spec {
    pub env: &'static str,
    pub dirs: &'static [&'static str],
    pub files: &'static [&'static str],
}

/// Where to look from. [`Roots::system`] reads the real ones; tests give their own.
#[derive(Clone, Debug, Default)]
pub struct Roots {
    pub cwd: Option<PathBuf>,
    pub exe_dir: Option<PathBuf>,
    pub home: Option<PathBuf>,
}

impl Roots {
    pub fn system() -> Roots {
        Roots {
            cwd: std::env::current_dir().ok(),
            exe_dir: std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)),
            home: std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    /// The file could not be opened as a library (missing, wrong CPU type, a dependency missing).
    CannotOpen(String),
    /// It opened but is not the library (or version) we need.
    Incompatible(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LoadError::CannotOpen(s) => write!(f, "cannot open it: {s}"),
            LoadError::Incompatible(s) => write!(f, "{s}"),
        }
    }
}

/// Nothing usable was found; `tried` lists every real file that was looked at and why it was turned down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotFound {
    pub env_var: &'static str,
    pub tried: Vec<(PathBuf, LoadError)>,
}

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.tried.is_empty() {
            return write!(f, "not found (build it, or set {})", self.env_var);
        }
        let list: Vec<String> = self.tried.iter().map(|(p, e)| format!("{}: {e}", p.display())).collect();
        write!(f, "found but unusable: {}", list.join("; "))
    }
}

/// Files worth trying, best first. Everything except the final bare names exists on disk.
pub fn candidates(spec: &Spec, roots: &Roots, env_value: Option<&str>) -> Vec<PathBuf> {
    if let Some(v) = env_value {
        return vec![PathBuf::from(v)];
    }
    let mut out: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        if p.is_file() && !out.contains(&p) {
            out.push(p);
        }
    };
    if let Some(exe) = &roots.exe_dir {
        for f in spec.files {
            add(exe.join(f));
        }
    }
    let mut bases: Vec<PathBuf> = Vec::new();
    for start in [&roots.cwd, &roots.exe_dir].into_iter().flatten() {
        for a in start.ancestors().take(MAX_UP) {
            if a.parent().is_none() {
                break; // the filesystem or drive root
            }
            bases.push(a.to_path_buf());
            if roots.home.as_deref() == Some(a) {
                break;
            }
        }
    }
    if let Some(home) = &roots.home {
        for docs in [home.join("Documents"), home.join("OneDrive").join("Documents")] {
            let mut below: Vec<PathBuf> = std::fs::read_dir(&docs).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            below.sort();
            bases.push(docs);
            bases.extend(below);
        }
    }
    for base in &bases {
        // `base` may be the project folder itself (running from inside it), or hold it
        let named_like_project = base.file_name().and_then(|n| n.to_str()).is_some_and(|n| spec.dirs.contains(&n));
        let holders = spec.dirs.iter().map(|d| base.join(d)).chain(named_like_project.then(|| base.clone()));
        for project in holders {
            for sub in ["build/Release", "build/RelWithDebInfo", "build", "build/Debug"] {
                for f in spec.files {
                    add(project.join(sub).join(f));
                }
            }
        }
    }
    out.extend(spec.files.iter().map(PathBuf::from));
    out
}

/// The first candidate `load` accepts, with its path.
pub fn first_that_loads<T>(spec: &Spec, candidates: &[PathBuf], load: impl Fn(&Path) -> Result<T, LoadError>) -> Result<(T, PathBuf), NotFound> {
    let mut not_found = NotFound { env_var: spec.env, tried: Vec::new() };
    for p in candidates {
        match load(p) {
            Ok(t) => return Ok((t, p.clone())),
            // a bare name the system does not know is not a failure worth reporting
            Err(LoadError::CannotOpen(_)) if p.components().count() == 1 => {}
            Err(e) => not_found.tried.push((p.clone(), e)),
        }
    }
    Err(not_found)
}

/// Search the real environment.
pub fn find<T>(spec: &Spec, load: impl Fn(&Path) -> Result<T, LoadError>) -> Result<(T, PathBuf), NotFound> {
    let env = std::env::var(spec.env).ok().filter(|v| !v.is_empty());
    first_that_loads(spec, &candidates(spec, &Roots::system(), env.as_deref()), load)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SPEC: Spec = Spec { env: "LO_TEST_LIB", dirs: &["ads", "ADS"], files: &["ads.dll", "libads.so"] };

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let p = std::env::temp_dir().join(format!("lofinder-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn file(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"x").unwrap();
            p
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn roots(t: &Tmp, cwd: &str) -> Roots {
        fs::create_dir_all(t.0.join(cwd)).unwrap();
        Roots { cwd: Some(t.0.join(cwd)), exe_dir: None, home: Some(t.0.clone()) }
    }
    fn real(v: Vec<PathBuf>) -> Vec<PathBuf> {
        v.into_iter().filter(|p| p.components().count() > 1).collect()
    }

    #[test]
    fn an_explicit_environment_value_is_the_only_candidate_even_if_missing() {
        let t = Tmp::new("env");
        t.file("ads/build/libads.so");
        assert_eq!(candidates(&SPEC, &roots(&t, "work"), Some("/nope/ads.dll")), vec![PathBuf::from("/nope/ads.dll")]);
    }

    #[test]
    fn a_sibling_project_is_found_from_inside_another_project_release_before_debug() {
        let t = Tmp::new("sib");
        let dbg = t.file("Black Mesa/ads/build/Debug/ads.dll");
        let rel = t.file("Black Mesa/ads/build/Release/ads.dll");
        let got = real(candidates(&SPEC, &roots(&t, "Black Mesa/lo-suite/vexlo"), None));
        assert_eq!(got, vec![rel, dbg]);
    }

    #[test]
    fn documents_and_one_folder_below_it_are_searched_when_nothing_is_nearby() {
        let t = Tmp::new("docs");
        let p = t.file("Documents/Black Mesa/ads/build/ads.dll");
        assert_eq!(real(candidates(&SPEC, &roots(&t, "elsewhere/deep"), None)), vec![p]);
    }

    #[test]
    fn folders_that_are_not_the_project_and_anything_above_home_are_never_searched() {
        let t = Tmp::new("safe");
        t.file("downloads/build/ads.dll");
        t.file("ads/build/ads.dll"); // above the home folder used below
        fs::create_dir_all(t.0.join("home/work")).unwrap();
        let r = Roots { cwd: Some(t.0.join("home/work")), exe_dir: None, home: Some(t.0.join("home")) };
        assert!(real(candidates(&SPEC, &r, None)).is_empty(), "{:?}", candidates(&SPEC, &r, None));
        let at_root = Roots { cwd: Some(PathBuf::from("/")), exe_dir: None, home: None };
        assert!(real(candidates(&SPEC, &at_root, None)).iter().all(|p| !p.starts_with("/ads")));
    }

    #[test]
    fn a_copy_next_to_the_program_wins_and_the_bare_names_come_last() {
        let t = Tmp::new("exe");
        let beside = t.file("bin/ads.dll");
        let sib = t.file("ads/build/ads.dll");
        let r = Roots { cwd: Some(t.0.clone()), exe_dir: Some(t.0.join("bin")), home: Some(t.0.clone()) };
        let got = candidates(&SPEC, &r, None);
        assert_eq!(got[0], beside);
        assert!(got.contains(&sib));
        assert_eq!(&got[got.len() - 2..], &[PathBuf::from("ads.dll"), PathBuf::from("libads.so")]);
    }

    #[test]
    fn a_rejected_library_is_reported_and_the_next_one_is_used() {
        let c = vec![PathBuf::from("/a/old.dll"), PathBuf::from("/a/good.dll")];
        let load = |p: &Path| if p.ends_with("good.dll") { Ok(7) } else { Err(LoadError::Incompatible("ABI 3, need 4".into())) };
        assert_eq!(first_that_loads(&SPEC, &c, load).unwrap(), (7, PathBuf::from("/a/good.dll")));
        let err = first_that_loads(&SPEC, &c[..1], load).unwrap_err();
        assert!(err.to_string().contains("old.dll") && err.to_string().contains("ABI 3, need 4"), "{err}");
    }

    #[test]
    fn a_bare_name_that_is_simply_absent_is_not_listed_as_a_failure() {
        let c = vec![PathBuf::from("ads.dll")];
        let err = first_that_loads(&SPEC, &c, |_| Err::<(), _>(LoadError::CannotOpen("no such file".into()))).unwrap_err();
        assert!(err.tried.is_empty() && err.to_string().contains("LO_TEST_LIB"), "{err}");
    }
}
