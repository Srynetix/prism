//! Clusters: pods, their logs, kube contexts, the vulnerability scan.


use prism_base::{i18n::tr, tr};
use super::State;


use crate::app::AppState;

use super::Cmd;

/// Environments block: the pods of a Deployment, to read their logs.
#[prism_macros::command]
pub async fn workload_pods(state: State<'_, AppState>, context: String, namespace: String, deployment: String) -> Cmd<Vec<crate::collectors::environments::PodInfo>> {
    if crate::demo::active() {
        return crate::demo::details::pods(&state.hub.subscribe().borrow(), &context, &namespace, &deployment).map_err(Into::into);
    }
    tracing::debug!("front: pods of {deployment} in {context} / {namespace}");
    state.pod_logs().pods(&context, &namespace, &deployment).await.map_err(Into::into)
}

/// Log of a pod's container; `previous`: the one from before its last restart. `lines`: how far back
/// (its last lines; 0, up to the container's start), the default tail when none.
#[prism_macros::command]
pub async fn pod_log(state: State<'_, AppState>, context: String, namespace: String, pod: String, container: Option<String>, previous: bool, lines: Option<u32>) -> Cmd<crate::collectors::environments::PodLog> {
    if crate::demo::active() {
        return crate::demo::details::pod_log(&state.hub.subscribe().borrow(), &context, &namespace, &pod, previous).map_err(Into::into);
    }
    state.pod_logs().log(&context, &namespace, &pod, container, previous, lines).await.map_err(Into::into)
}

/// A pod Prism shows, in the Pods block or in an environment's namespace (the logs pane of either).
fn pod_shown(state: &AppState, context: &str, namespace: &str, pod: &str) -> Result<(), String> {
    let covered = state.pod_logs().covers(context, namespace);
    pod_shown_in(&state.hub.subscribe().borrow(), covered, context, namespace, pod)
}

/// `pod_shown`, on a snapshot: one of its Pods block's, or in a namespace an environment covers
/// (`covered`).
fn pod_shown_in(snap: &crate::state::Snapshot, covered: bool, context: &str, namespace: &str, pod: &str) -> Result<(), String> {
    let shown = snap.pods.iter().any(|p| p.context == context && p.namespace == namespace && p.name == pod);
    if !shown && !covered {
        return Err(tr!("{context} / {namespace} is neither a followed pod nor an environment", context = context, namespace = namespace));
    }
    Ok(())
}

/// A pod may get a shell: `[clusters] shell` on, and the pod one Prism shows.
fn shell_allowed(state: &AppState, pod: &crate::agents::PodRef) -> Result<(), String> {
    if !state.hub.subscribe().borrow().pod_shell {
        return Err(tr("a shell in a pod is off ([clusters] shell)").into());
    }
    pod_shown(state, &pod.context, &pod.namespace, &pod.pod)
}

/// A pod's CPU and memory over its last `minutes`: from Google Managed Prometheus for a GKE context
/// (`[clusters] gcp_metrics`), otherwise what Prism kept of a `[[pods]]` target's.
#[prism_macros::command]
pub async fn pod_usage_history(state: State<'_, AppState>, context: String, namespace: String, pod: String, minutes: u32) -> Cmd<crate::state::UsageHistory> {
    if crate::demo::active() {
        return crate::demo::details::pod_usage_history(&state.hub.subscribe().borrow(), &context, &namespace, &pod, minutes).map_err(Into::into);
    }
    if !state.hub.subscribe().borrow().pod_history {
        return Err(tr("a pod's usage over time is off ([clusters] usage_history)").into());
    }
    pod_shown(&state, &context, &namespace, &pod)?;
    let gcp = crate::config::load(&crate::config_path()).map(|c| c.clusters.gcp_metrics).unwrap_or(true);
    // A followed pod: its key in Prism's readings, its limits already read.
    let followed = state.hub.subscribe().borrow().pods.iter().find(|p| p.context == context && p.namespace == namespace && p.name == pod).map(|p| (crate::collectors::pods::usage_key(&p.target, &namespace, &pod), (p.cpu_limit_millis, p.mem_limit_bytes)));
    let (kept_key, limits) = followed.map_or((None, None), |(k, l)| (Some(k), Some(l)));
    let request = crate::collectors::pod_history::Request { context: &context, namespace: &namespace, pod: &pod, minutes, gcp, kept_key, limits };
    crate::collectors::pod_history::history(request).await.map_err(|e| format!("{e:#}").into())
}

/// The pod's shells still open (`kubectl exec`, kept by tmux).
#[prism_macros::command]
pub async fn pod_shells(state: State<'_, AppState>, pod: crate::agents::PodRef) -> Cmd<Vec<crate::agents::Shell>> {
    if crate::demo::active() {
        return Ok(Vec::new());
    }
    shell_allowed(&state, &pod)?;
    state.agents.pod_shells(&pod).await.map_err(Into::into)
}

/// Opens the pod's shell `n`, or a new one (`null`): its terminal key.
#[prism_macros::command]
pub async fn pod_shell(state: State<'_, AppState>, pod: crate::agents::PodRef, n: Option<u32>) -> Cmd<String> {
    if crate::demo::active() {
        return Ok(format!("{}kp0000000000000000:{}", crate::agents::SHELL, n.unwrap_or(1)));
    }
    shell_allowed(&state, &pod)?;
    tracing::info!("front: shell in {} / {} / {}", pod.context, pod.namespace, pod.pod);
    state.agents.pod_shell(&pod, n).await.map_err(Into::into)
}

/// Closes the pod's shell `n`, whatever it runs.
#[prism_macros::command]
pub async fn pod_close_shell(state: State<'_, AppState>, pod: crate::agents::PodRef, n: u32) -> Cmd {
    state.agents.close_pod_shell(&pod, n).await.map_err(Into::into)
}

use crate::blocks::container_files::{Container, ContainerFileText, ContainerListing, ContainerRef, ContainerSave};
use prism_core::config::FileAccess;

/// A container whose files may be reached: one Prism shows (the Docker block's, a pod of the Pods
/// block or of an environment), its block's `files` letting it (`write`: files sent into it).
fn files_container(state: &AppState, target: &ContainerRef, write: bool) -> Result<Container, String> {
    let pod_files = state.hub.subscribe().borrow().pod_files;
    let docker = |id: &str| crate::blocks::docker::files_target(id).map(|(context, _, access)| (context, access));
    files_gate(target, write, docker, pod_files, |p| pod_shown(state, &p.context, &p.namespace, &p.pod))
}

/// What `files_container` decides, apart from where it reads it: `docker`, the Docker block's
/// answer for a container (its context and `[docker] files`; refused when off or not one it
/// shows); `pod_files`, `[clusters] files`; `pod_shown`, whether Prism shows the pod.
fn files_gate(target: &ContainerRef, write: bool, docker: impl FnOnce(&str) -> anyhow::Result<(String, FileAccess)>, pod_files: FileAccess, pod_shown: impl FnOnce(&crate::agents::PodRef) -> Result<(), String>) -> Result<Container, String> {
    let (container, access) = match target {
        ContainerRef::Docker { id } => {
            let (context, access) = docker(id).map_err(|e| e.to_string())?;
            (Container::docker(&context, id).map_err(|e| e.to_string())?, access)
        }
        ContainerRef::Pod(pod) => {
            if pod_files == FileAccess::Off {
                return Err(tr("a pod's files are off ([clusters] files)").into());
            }
            pod_shown(pod)?;
            (Container::pod(pod.clone()).map_err(|e| e.to_string())?, pod_files)
        }
    };
    if write && access != FileAccess::Write {
        let key = if matches!(target, ContainerRef::Docker { .. }) { "[docker] files" } else { "[clusters] files" };
        return Err(tr!("sending files into a container is off ({key} = \"write\")", key = key));
    }
    Ok(container)
}

/// A container's folder (`path`; empty: its working folder): its entries, folders first.
#[prism_macros::command]
pub async fn container_files(state: State<'_, AppState>, target: ContainerRef, path: String) -> Cmd<ContainerListing> {
    let c = files_container(&state, &target, false)?;
    c.list(&path).await.map_err(Into::into)
}

/// A container's file, shown: its first MB, as text unless binary.
#[prism_macros::command]
pub async fn container_file_text(state: State<'_, AppState>, target: ContainerRef, path: String) -> Cmd<ContainerFileText> {
    let c = files_container(&state, &target, false)?;
    c.text(&path).await.map_err(Into::into)
}

/// Where `path` leads in the container, its links followed (a phone's read checked by it).
pub async fn container_real_path(state: &AppState, target: &ContainerRef, path: &str) -> Result<String, String> {
    let c = files_container(state, target, false)?;
    c.real_path(path).await.map_err(|e| e.to_string())
}

/// A container's file, or folder (`dir`) as a `.tar.gz`, written where the save dialog said.
#[prism_macros::command]
pub async fn container_files_export(state: State<'_, AppState>, target: ContainerRef, path: String, dir: bool, dest: String) -> Cmd {
    let c = files_container(&state, &target, false)?;
    tracing::info!("front: {path} of a container downloaded");
    c.save(&path, dir, std::path::Path::new(&dest), crate::agents::files::MAX_DOWNLOAD, |p| std::fs::File::create(p)).await.map_err(Into::into)
}

/// The same made ready for a phone: a file of Prism's own the remote serves it once, one at a time.
#[prism_macros::command]
pub async fn container_files_download(state: State<'_, AppState>, target: ContainerRef, path: String, dir: bool) -> Cmd<crate::agents::files::Prepared> {
    let c = files_container(&state, &target, false)?;
    // One at a time: each may write up to 256 MB before the remote serves it, and the room left is
    // counted from what is already written.
    static ONE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let _turn = ONE.acquire().await.map_err(|e| e.to_string())?;
    let dest = state.agents.download_slot()?;
    c.save(&path, dir, &dest, crate::agents::files::MAX_DOWNLOAD, prism_base::files::create_private).await?;
    let base = path.trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or("root");
    let name = if dir { format!("{base}.tar.gz") } else { base.to_string() };
    Ok(crate::agents::files::Prepared { name, path: dest.display().to_string() })
}

/// Files of the computer (`sources`, from its file dialog or dropped on the window) sent into a
/// container's folder `dir`, each under its own name: how many.
#[prism_macros::command]
pub async fn container_files_upload(state: State<'_, AppState>, target: ContainerRef, dir: String, sources: Vec<String>) -> Cmd<usize> {
    let c = files_container(&state, &target, true)?;
    let sources: Vec<std::path::PathBuf> = sources.into_iter().map(Into::into).collect();
    c.upload(&dir, &sources).await.map_err(Into::into)
}

/// A file dropped on the window (its bytes in base64: the window has no path for it) sent into a
/// container's folder `dir` as `name`.
#[prism_macros::command]
pub async fn container_files_put(state: State<'_, AppState>, target: ContainerRef, dir: String, name: String, data: String) -> Cmd {
    use base64::Engine;
    let c = files_container(&state, &target, true)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| tr!("{name}: unreadable data ({error})", name = name, error = e))?;
    c.put(&dir, &name, &bytes).await.map_err(Into::into)
}

/// A container's text file edited in the drawer, written over in place. With `expected` (its
/// fingerprint when read), left as it is when it changed since: its text now comes back.
#[prism_macros::command]
pub async fn container_file_save(state: State<'_, AppState>, target: ContainerRef, path: String, text: String, expected: Option<String>) -> Cmd<ContainerSave> {
    let c = files_container(&state, &target, true)?;
    tracing::info!("front: {path} of a container edited");
    c.rewrite(&path, &text, expected.as_deref()).await.map_err(Into::into)
}

/// Settings: the `kubectl` contexts, to pick them rather than type them.
#[prism_macros::command]
pub async fn kube_contexts() -> Cmd<Vec<String>> {
    let out = crate::platform::command("kubectl").args(["config", "get-contexts", "-o", "name"]).output().await?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

/// Reruns the Trivy scan without waiting for the next day; the result arrives through the snapshot.
#[prism_macros::command]
pub fn rescan_vulnerabilities() {
    if crate::demo::active() {
        return;
    }
    crate::collectors::vulnerabilities::rescan();
}

/// Asks the registry about each scanned image: its tag's digest now (changed since the scan),
/// a newer tag published. Nothing is pulled nor scanned.
#[prism_macros::command]
pub fn vulnerabilities_check() {
    if crate::demo::active() {
        return;
    }
    crate::collectors::vulnerabilities::check_registry();
}

/// Scans one image again (its line, `cart-api · prod`), not the whole lot.
#[prism_macros::command]
pub fn vulnerabilities_rescan_image(project: String) {
    if crate::demo::active() {
        return;
    }
    crate::collectors::vulnerabilities::rescan_image(&project);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::PodRef;

    /// A pod's files: `[clusters] files` off, read (its default) or write, and a pod Prism shows only.
    #[test]
    fn a_pod_s_files_follow_clusters_files() {
        let hub = crate::state::Hub::new();
        crate::demo::fill(&hub, chrono::Utc::now());
        let snap = hub.subscribe().borrow().clone();
        let p = &snap.pods[0];
        let shown = PodRef { context: p.context.clone(), namespace: p.namespace.clone(), pod: p.name.clone(), container: None };
        let gate = |target: &ContainerRef, write: bool, files: FileAccess| files_gate(target, write, |_| anyhow::bail!("not Docker"), files, |p| pod_shown_in(&snap, false, &p.context, &p.namespace, &p.pod));
        let target = ContainerRef::Pod(shown.clone());
        // Read: listed, shown, downloaded; nothing sent into it nor edited (upload, put, save).
        assert_eq!(gate(&target, false, FileAccess::Read), Ok(Container::Pod(shown.clone())));
        assert!(gate(&target, true, FileAccess::Read).unwrap_err().contains("[clusters] files"));
        assert!(gate(&target, true, FileAccess::Write).is_ok());
        assert!(gate(&target, false, FileAccess::Off).unwrap_err().contains("[clusters] files"));
        // A pod Prism does not show, whatever `files`; one of a namespace an environment covers is.
        let hidden = ContainerRef::Pod(PodRef { pod: "vault-0".into(), ..shown.clone() });
        assert!(gate(&hidden, false, FileAccess::Write).unwrap_err().contains("neither a followed pod"));
        assert!(pod_shown_in(&snap, true, &p.context, &p.namespace, "vault-0").is_ok());
        // Shown, its names still checked before they reach kubectl.
        assert!(files_gate(&ContainerRef::Pod(PodRef { container: Some("--all".into()), ..shown }), false, |_| anyhow::bail!("not Docker"), FileAccess::Write, |_| Ok(())).is_err());
    }

    /// A Docker container's files: what the Docker block says of it (`[docker] files`, a container
    /// it shows), never `[clusters] files`.
    #[test]
    fn a_docker_container_s_files_follow_docker_files() {
        let target = ContainerRef::Docker { id: "c1".into() };
        let gate = |write: bool, block: anyhow::Result<FileAccess>| files_gate(&target, write, move |_| block.map(|a| ("orbstack".to_string(), a)), FileAccess::Write, |_| Err("not a pod".into()));
        assert_eq!(gate(false, Ok(FileAccess::Read)), Ok(Container::docker("orbstack", "c1").unwrap()));
        assert!(gate(true, Ok(FileAccess::Read)).unwrap_err().contains("[docker] files"));
        assert!(gate(true, Ok(FileAccess::Write)).is_ok());
        assert_eq!(gate(false, Err(anyhow::anyhow!("container c1 is not one Prism displays"))), Err("container c1 is not one Prism displays".to_string()));
        let bad = ContainerRef::Docker { id: "-v".into() };
        assert!(files_gate(&bad, false, |_| Ok((String::new(), FileAccess::Write)), FileAccess::Write, |_| Ok(())).is_err());
    }

    /// The commands that send files into a container or edit one ask the gate for writing; the
    /// others, for reading.
    #[test]
    fn the_commands_that_write_ask_for_it() {
        let code = include_str!("infra.rs");
        let commands = [("container_files", false), ("container_file_text", false), ("container_files_export", false), ("container_files_download", false), ("container_files_upload", true), ("container_files_put", true), ("container_file_save", true)];
        for (command, write) in commands {
            let body = code.split(&format!("pub async fn {command}(")).nth(1).and_then(|b| b.split("\n}\n").next()).unwrap_or_default();
            assert!(body.contains(&format!("files_container(&state, &target, {write})")), "{command}");
        }
    }
}
