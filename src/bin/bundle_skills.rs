use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;
use skillindex::registry::{get_registry_dir, load_registry_from_dir};

/// Empaqueta un `skills-registry/` verificado en un tar.gz determinista.
/// Pensado para publicarse como asset del release y permitir installs offline.
#[derive(Parser, Debug)]
#[command(name = "bundle-skills", about = "Pack a verified skills-registry into a deterministic tar.gz")]
struct Args {
    /// Directorio del registry (default: el que resuelve skillindex).
    #[arg(long, value_name = "DIR")]
    registry_dir: Option<PathBuf>,
    /// Archivo .tar.gz de salida.
    #[arg(long, value_name = "FILE")]
    out: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackReport {
    pub skills: usize,
    pub files: usize,
    pub sha256: String,
}

pub fn pack_registry_to_tar_gz(registry_dir: &Path, out_path: &Path) -> Result<PackReport, String> {
    let registry = load_registry_from_dir(registry_dir).ok_or_else(|| {
        format!(
            "no hay skills-registry/index.json en {}",
            registry_dir.display()
        )
    })?;
    let mut names: Vec<&String> = registry.skills.keys().collect();
    names.sort();
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
    }
    // Escribir a un temporal y renombrar solo al final: nunca dejar bundle a medias.
    let tmp_path: PathBuf = out_path.with_extension("tmp");
    let result: Result<PackReport, String> = (|| {
        let file: fs::File = fs::File::create(&tmp_path)
            .map_err(|e| format!("no se pudo crear {}: {e}", tmp_path.display()))?;
        let gz: flate2::write::GzEncoder<fs::File> =
            flate2::write::GzEncoder::new(file, flate2::Compression::best());
        let mut builder: tar::Builder<_> = tar::Builder::new(gz);
        // Modo determinista: orden fijo + headers fijos (mtime/uid/gid/mode).
        builder.mode(tar::HeaderMode::Deterministic);
        let mut nfiles: usize = 0;
        for name in &names {
            let entry = &registry.skills[*name];
            let verdict = skillindex::registry::verify_registry_entry(name, entry, registry_dir);
            if !verdict.ok {
                return Err(format!(
                    "skill {name} no verifica: {}",
                    verdict.reason.unwrap_or_default()
                ));
            }
            let skill_dir: PathBuf = registry_dir.join(name);
            let mut files: Vec<String> = entry.files.clone();
            files.sort();
            for rel in &files {
                let abs: PathBuf = skillindex::infra::hash::join_registry_rel(&skill_dir, rel)
                    .map_err(|e| format!("skill {name}: {e}"))?;
                let data: Vec<u8> = fs::read(&abs)
                    .map_err(|e| format!("skill {name}: no se pudo leer {rel}: {e}"))?;
                let normalized: String =
                    skillindex::infra::hash::normalize_registry_rel_path(rel);
                let arc_path: String = format!("skills-registry/{name}/{normalized}");
                let mut header: tar::Header = tar::Header::new_gnu();
                header.set_size(data.len() as u64);
                header.set_mode(0o644);
                header.set_uid(0);
                header.set_gid(0);
                header.set_mtime(0);
                header.set_cksum();
                builder
                    .append_data(&mut header, &arc_path, data.as_slice())
                    .map_err(|e| format!("skill {name}: error tar en {rel}: {e}"))?;
                nfiles += 1;
            }
        }
        let gz = builder
            .into_inner()
            .map_err(|e| format!("error al cerrar tar: {e}"))?;
        gz.finish()
            .map_err(|e| format!("error al cerrar gzip: {e}"))?;
        let sha256: String = skillindex::infra::hash::sha256_file(&tmp_path)
            .map_err(|e| format!("no se pudo hashear el bundle: {e}"))?;
        Ok(PackReport {
            skills: names.len(),
            files: nfiles,
            sha256,
        })
    })();
    match result {
        Ok(report) => {
            fs::rename(&tmp_path, out_path)
                .map_err(|e| format!("no se pudo publicar el bundle: {e}"))?;
            Ok(report)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

fn main() {
    let args: Args = Args::parse();
    let cwd: PathBuf = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let out_abs: PathBuf = cwd.join(&args.out);
    println!("   cwd: {}", cwd.display());
    println!("   out: {}", out_abs.display());
    let registry_dir: PathBuf = args
        .registry_dir
        .clone()
        .unwrap_or_else(get_registry_dir);
    if load_registry_from_dir(&registry_dir).is_none() {
        eprintln!(
            "   ✘ no hay skills-registry/index.json en {}",
            registry_dir.display()
        );
        std::process::exit(1);
    }
    match pack_registry_to_tar_gz(&registry_dir, &args.out) {
        Ok(report) => {
            // Verificación post-rename: el archivo final debe existir, no estar
            // vacío y coincidir con el hash reportado (fail loud en CI).
            let meta: fs::Metadata = fs::metadata(&args.out).map_err(|e| {
                eprintln!("   ✘ bundle ausente tras publicar: {e}");
                std::process::exit(1);
            })
            .unwrap();
            let final_sha: String = skillindex::infra::hash::sha256_file(&args.out)
                .unwrap_or_default();
            println!(
                "   final: {} bytes sha256 {}",
                meta.len(),
                final_sha
            );
            if meta.len() == 0 || final_sha != report.sha256 {
                eprintln!("   ✘ bundle final inválido (vacío o hash distinto)");
                std::process::exit(1);
            }
            println!(
                "   ✔ bundle: {} skills, {} files -> {} (sha256 {})",
                report.skills,
                report.files,
                args.out.display(),
                report.sha256
            );
        }
        Err(e) => {
            eprintln!("   ✘ bundle falló: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn fixture_registry(dir: &Path, tamper: bool) {
        let skills: Vec<(&str, Vec<(&str, &str)>)> = vec![
            ("skill-a", vec![("SKILL.md", "# A"), ("references/n.md", "n")]),
            ("skill-b", vec![("SKILL.md", "# B")]),
        ];
        let mut index_skills: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
        for (name, files) in &skills {
            let skill_dir: PathBuf = dir.join(name);
            fs::create_dir_all(&skill_dir).unwrap();
            let mut sha: HashMap<String, String> = HashMap::new();
            let mut entries: Vec<(String, String)> = Vec::new();
            for (rel, content) in files {
                let body: &str = if tamper && *rel == "SKILL.md" {
                    "TAMPERED"
                } else {
                    content
                };
                let p: PathBuf = skill_dir.join(rel);
                if let Some(parent) = p.parent() {
                    fs::create_dir_all(parent).unwrap();
                }
                fs::write(&p, body).unwrap();
                // El índice siempre declara el hash del contenido original.
                let h: String =
                    skillindex::infra::hash::sha256_buffer(content.as_bytes());
                sha.insert(rel.to_string(), h.clone());
                entries.push((rel.to_string(), h));
            }
            entries.sort();
            let bundle: String = skillindex::infra::hash::bundle_hash(&entries);
            index_skills.insert(
                name.to_string(),
                serde_json::json!({
                    "source": "owner/repo",
                    "skillPath": format!("owner/repo/{name}"),
                    "commitSha": "deadbeef",
                    "files": files.iter().map(|(r, _)| r).collect::<Vec<_>>(),
                    "sha256": sha,
                    "bundleHash": bundle,
                    "review": {"status": "approved", "flags": [], "summary": "t",
                               "model": "t", "promptVersion": "1.0", "reviewedAt": "2026-01-01T00:00:00Z"},
                    "securityCheck": null,
                }),
            );
        }
        let index: serde_json::Value = serde_json::json!({
            "version": 1,
            "generatedAt": "2026-01-01T00:00:00Z",
            "reviewer": {"model": "t", "promptVersion": "1.0"},
            "skills": index_skills,
        });
        fs::write(
            dir.join("index.json"),
            serde_json::to_string_pretty(&index).unwrap(),
        )
        .unwrap();
    }

    fn unpack_all(bundle: &Path, dest: &Path) {
        let data: Vec<u8> = fs::read(bundle).unwrap();
        let gz: flate2::read::GzDecoder<&[u8]> =
            flate2::read::GzDecoder::new(data.as_slice());
        let mut ar: tar::Archive<_> = tar::Archive::new(gz);
        ar.unpack(dest).unwrap();
    }

    #[test]
    fn roundtrip_preserves_bytes() {
        let tmp: tempfile::TempDir = tempfile::tempdir().unwrap();
        let reg: PathBuf = tmp.path().join("skills-registry");
        fs::create_dir_all(&reg).unwrap();
        fixture_registry(&reg, false);
        let out: PathBuf = tmp.path().join("bundle.tar.gz");
        let report: PackReport = pack_registry_to_tar_gz(&reg, &out).unwrap();
        assert_eq!(report.skills, 2);
        assert_eq!(report.files, 3);
        let dest: PathBuf = tmp.path().join("out");
        fs::create_dir_all(&dest).unwrap();
        unpack_all(&out, &dest);
        assert_eq!(
            fs::read_to_string(dest.join("skills-registry/skill-a/SKILL.md")).unwrap(),
            "# A"
        );
        assert_eq!(
            fs::read_to_string(dest.join("skills-registry/skill-b/SKILL.md")).unwrap(),
            "# B"
        );
    }

    #[test]
    fn pack_is_deterministic() {
        let tmp: tempfile::TempDir = tempfile::tempdir().unwrap();
        let reg: PathBuf = tmp.path().join("skills-registry");
        fs::create_dir_all(&reg).unwrap();
        fixture_registry(&reg, false);
        let o1: PathBuf = tmp.path().join("a.tar.gz");
        let o2: PathBuf = tmp.path().join("b.tar.gz");
        let r1: PackReport = pack_registry_to_tar_gz(&reg, &o1).unwrap();
        let r2: PackReport = pack_registry_to_tar_gz(&reg, &o2).unwrap();
        assert_eq!(r1.sha256, r2.sha256);
        assert_eq!(fs::read(&o1).unwrap(), fs::read(&o2).unwrap());
    }

    #[test]
    fn pack_fails_closed_on_tamper() {
        let tmp: tempfile::TempDir = tempfile::tempdir().unwrap();
        let reg: PathBuf = tmp.path().join("skills-registry");
        fs::create_dir_all(&reg).unwrap();
        fixture_registry(&reg, true);
        let out: PathBuf = tmp.path().join("bundle.tar.gz");
        let err: String = pack_registry_to_tar_gz(&reg, &out).unwrap_err();
        assert!(err.contains("skill-a"), "debe nombrar la skill: {err}");
        assert!(!out.exists(), "no debe dejar bundle a medias");
    }
}
