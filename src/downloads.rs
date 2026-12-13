pub(crate) mod transcript;

use crate::api::streams;
use crate::api::types::{CaptionTrack, VideoItem};
use crate::i18n::{t as translate, tf};
use crate::store;
use parking_lot::Mutex;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub enum JobStatus {
    Queued,
    Running,
    Done(String),
    Failed(String),
    Cancelled,
}

#[derive(Clone)]
pub struct Job {
    pub id: u64,
    pub video: VideoItem,
    pub format: String,
    pub status: JobStatus,
    pub progress: f32,
    pub detail: String,
    pub cancel: Arc<AtomicBool>,
}

struct DownloadsState {
    jobs: Arc<Mutex<Vec<Job>>>,
    next: AtomicU64,
}

static DOWNLOADS: OnceLock<DownloadsState> = OnceLock::new();

fn state() -> &'static DownloadsState {
    DOWNLOADS.get_or_init(|| DownloadsState {
        jobs: Arc::new(Mutex::new(Vec::new())),
        next: AtomicU64::new(0),
    })
}

pub fn jobs_snapshot() -> Vec<Job> {
    state().jobs.lock().clone()
}

pub const TRANSCRIPTS: &[(&str, &str)] = &[("txt", "Transcript (.txt)"), ("srt", "Subtitles (.srt)")];

pub const FORMATS: &[(&str, &str, bool)] = &[
    ("1080", "1080p (recommended)", false),
    ("mp4", "MP4 (H.264 + AAC, 1080p)", true),
    ("mp4-720", "MP4 (H.264 + AAC, 720p)", false),
    ("mp4-480", "MP4 (H.264 + AAC, 480p)", false),
    ("mp4-360", "MP4 (H.264 + AAC, 360p)", false),
    ("best", "Best available (up to 4K, large files)", true),
    ("720", "Up to 720p", false),
    ("480", "Up to 480p", false),
    ("audio", "Audio only", true),
];

pub fn start_many(videos: Vec<VideoItem>) {
    if videos.is_empty() {
        return;
    }
    let items = videos.into_iter().map(|v| (v, None, None)).collect();
    start_items(items);
}

pub fn start(video: VideoItem, format: Option<String>) {
    start_with_track(video, format, None);
}

#[derive(Clone, Debug)]
pub enum DownloadPrompt {
    NeedYtdlp { items: Vec<(VideoItem, String)> },
    NeedFfmpeg { items: Vec<(VideoItem, String)> },
}

pub fn merge_download_prompt(
    existing: &mut Option<crate::ui::state::Modal>,
    incoming: DownloadPrompt,
) {
    use crate::ui::state::Modal;
    match (existing.as_mut(), incoming) {
        (
            Some(Modal::DownloadPrompt(DownloadPrompt::NeedYtdlp { items })),
            DownloadPrompt::NeedYtdlp { items: more },
        ) => {
            items.extend(more);
        }
        (
            Some(Modal::DownloadPrompt(DownloadPrompt::NeedFfmpeg { items })),
            DownloadPrompt::NeedFfmpeg { items: more },
        ) => {
            items.extend(more);
        }
        (_, prompt) => {
            *existing = Some(Modal::DownloadPrompt(prompt));
        }
    }
}

static FOLDER_PICKER_PENDING: Mutex<Option<Vec<(VideoItem, Option<String>, Option<CaptionTrack>)>>> =
    Mutex::new(None);

pub fn start_many_with_format(videos: Vec<VideoItem>, format: &str) {
    if videos.is_empty() {
        return;
    }
    let items = videos
        .into_iter()
        .map(|v| (v, Some(format.to_string()), None))
        .collect();
    start_items(items);
}

pub fn start_with_track(video: VideoItem, format: Option<String>, track: Option<CaptionTrack>) {
    start_items(vec![(video, format, track)]);
}

fn start_items(items: Vec<(VideoItem, Option<String>, Option<CaptionTrack>)>) {
    if items.is_empty() {
        return;
    }
    let s = store::settings_snapshot();
    if !s.download_dir_chosen {
        let mut pending = FOLDER_PICKER_PENDING.lock();
        if let Some(ref mut queued) = *pending {
            queued.extend(items);
            return;
        }
        *pending = Some(items);
        drop(pending);
        crate::events::dispatch(move |_state, tx| {
            let opts = rune::FileDialogOptions {
                title: translate("Choose download folder").into(),
                ..Default::default()
            };
            tx.open_folder(opts, move |state: &mut crate::ui::state::AppState, res, _| {
                let queued = FOLDER_PICKER_PENDING.lock().take().unwrap_or_default();
                if let Ok(Some(dir)) = res {
                    let d = dir.to_string_lossy().into_owned();
                    store::update_settings(|st| {
                        st.download_dir = d.clone();
                        st.download_dir_chosen = true;
                    });
                    state.download_dir_edit = rune::TextEdit::new(&d);
                    if !queued.is_empty() {
                        start_items(queued);
                    }
                }
            });
        });
        return;
    }

    let mut direct = Vec::new();
    let mut need_tools = Vec::new();
    for (video, format, track) in items {
        let fmt = format.unwrap_or_else(|| s.download_format.clone());
        let transcript = TRANSCRIPTS.iter().any(|(format, _)| *format == fmt);
        if transcript || fmt == "audio" || fmt == "single" {
            direct.push((video, fmt, track));
        } else {
            need_tools.push((video, fmt));
        }
    }

    let mut enqueued = 0usize;
    let total_direct_single = direct.len() == 1 && need_tools.is_empty();
    for (video, fmt, track) in direct {
        enqueue_job(video, fmt, track, total_direct_single);
        enqueued += 1;
    }

    if !need_tools.is_empty() {
        let mut pending = TOOLS_PENDING.lock();
        if streams::ytdlp_path().is_none() {
            if YTDLP_FETCHING.load(Ordering::SeqCst) {
                pending.ytdlp.extend(need_tools);
            } else {
                drop(pending);
                let prompt = DownloadPrompt::NeedYtdlp { items: need_tools };
                crate::events::dispatch(move |state, _| {
                    merge_download_prompt(&mut state.modal, prompt);
                });
            }
        } else if ffmpeg_path().is_none() {
            if FFMPEG_FETCHING.load(Ordering::SeqCst) {
                pending.ffmpeg.extend(need_tools);
            } else {
                drop(pending);
                let prompt = DownloadPrompt::NeedFfmpeg { items: need_tools };
                crate::events::dispatch(move |state, _| {
                    merge_download_prompt(&mut state.modal, prompt);
                });
            }
        } else {
            drop(pending);
            let single = enqueued == 0 && need_tools.len() == 1;
            for (video, fmt) in need_tools {
                enqueue_job(video, fmt, None, single);
                enqueued += 1;
            }
        }
    }

    if enqueued > 1 {
        crate::events::toast(tf!("Downloading {0} videos", enqueued));
    }
}

pub fn queue_many_for_ytdlp(items: Vec<(VideoItem, String)>) {
    if items.is_empty() {
        return;
    }
    let mut pending = TOOLS_PENDING.lock();
    if streams::ytdlp_path().is_some() {
        drop(pending);
        start_items(items.into_iter().map(|(v, f)| (v, Some(f), None)).collect());
        return;
    }
    pending.ytdlp.extend(items);
    drop(pending);
    fetch_ytdlp();
}

pub fn queue_many_for_ffmpeg(items: Vec<(VideoItem, String)>) {
    if items.is_empty() {
        return;
    }
    let mut pending = TOOLS_PENDING.lock();
    if ffmpeg_path().is_some() {
        drop(pending);
        start_items(items.into_iter().map(|(v, f)| (v, Some(f), None)).collect());
        return;
    }
    pending.ffmpeg.extend(items);
    drop(pending);
    fetch_ffmpeg();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClaimSlot {
    Claimed,
    Busy,
    Cancelled,
}

pub(crate) fn claim_slot(jobs: &Mutex<Vec<Job>>, jid: u64, cancel: &AtomicBool) -> ClaimSlot {
    let mut list = jobs.lock();
    if cancel.load(Ordering::SeqCst) {
        if let Some(j) = list.iter_mut().find(|j| j.id == jid) {
            j.status = JobStatus::Cancelled;
        }
        return ClaimSlot::Cancelled;
    }
    let running = list.iter().filter(|j| j.status == JobStatus::Running).count();
    if running >= 3 {
        return ClaimSlot::Busy;
    }
    if let Some(j) = list.iter_mut().find(|j| j.id == jid) {
        j.status = JobStatus::Running;
    }
    ClaimSlot::Claimed
}

fn enqueue_job(video: VideoItem, fmt: String, track: Option<CaptionTrack>, announce: bool) {
    let id = state().next.fetch_add(1, Ordering::SeqCst) + 1;
    let job = Job {
        id,
        video: video.clone(),
        format: fmt,
        status: JobStatus::Queued,
        progress: 0.0,
        detail: String::new(),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let jobs = state().jobs.clone();
    jobs.lock().push(job.clone());
    if announce {
        crate::events::toast(tf!("Downloading “{0}”", video.title));
    }
    crate::events::refresh();
    let jid = job.id;
    let cancel = job.cancel.clone();
    let track_name = track.as_ref().map(|t| transcript::display_name(t).to_owned());
    let is_srt = job.format == "srt";
    std::thread::spawn(move || {
        let update = |f: &dyn Fn(&mut Job)| {
            if let Some(j) = jobs.lock().iter_mut().find(|j| j.id == jid) {
                f(j);
            }
            crate::events::refresh();
        };
        loop {
            match claim_slot(&jobs, jid, &cancel) {
                ClaimSlot::Claimed => {
                    crate::events::refresh();
                    break;
                }
                ClaimSlot::Cancelled => {
                    crate::events::refresh();
                    return;
                }
                ClaimSlot::Busy => {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
        let res = run_job(&job, track.as_ref(), &cancel, &|p, detail| {
            update(&|j| {
                j.progress = p;
                j.detail = detail.to_string();
            })
        })
        .map(|path| resolve_output(&path, &job.video.id).unwrap_or(path));
        match res {
            Ok(path) => {
                update(&|j| {
                    j.status = JobStatus::Done(path.clone());
                    j.progress = 1.0;
                });
                if let Some(name) = track_name {
                    crate::events::toast(if is_srt {
                        tf!("Subtitles saved · {0}", name)
                    } else {
                        tf!("Transcript saved · {0}", name)
                    });
                }
            }
            Err(_) if cancel.load(Ordering::SeqCst) => {
                update(&|j| j.status = JobStatus::Cancelled);
            }
            Err(e) => update(&|j| j.status = JobStatus::Failed(e.to_string())),
        }
        save_history();
    });
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c })
        .collect::<String>()
        .trim()
        .chars()
        .take(150)
        .collect()
}

fn custom_name(video: &crate::api::types::VideoItem, template: &str) -> Option<String> {
    if template.trim().is_empty() {
        return None;
    }
    let name = template
        .replace("{title}", &video.title)
        .replace("{channel}", &video.channel_name)
        .replace("{id}", &video.id);
    let name = sanitize(&name).trim_end_matches('.').trim().to_string();
    (!name.is_empty()).then_some(name)
}

fn ytdlp_format(format: &str) -> String {
    match format {
        "audio" => "bestaudio[ext=m4a]/bestaudio".to_string(),
        "single" => "b".to_string(),
        "mp4" => mp4_format(1080),
        f if f.starts_with("mp4-") => mp4_format(f[4..].parse().unwrap_or(1080)),
        "best" => "bv*+ba/b".to_string(),
        h => format!("bv*[height<={h}]+ba/b[height<={h}]/b"),
    }
}

fn mp4_format(height: u16) -> String {
    format!("bv*[height<={height}][vcodec^=avc1][ext=mp4]+ba[acodec^=mp4a][ext=m4a]/b[height<={height}][ext=mp4]")
}

fn run_job(
    job: &Job,
    track: Option<&CaptionTrack>,
    cancel: &Arc<AtomicBool>,
    progress: &dyn Fn(f32, &str),
) -> anyhow::Result<String> {
    let s = store::settings_snapshot();
    let custom = custom_name(&job.video, &s.download_name);
    let ytdlp_name = custom.as_ref().map(|n| n.replace('%', "%%"));
    let dir = std::path::PathBuf::from(if s.download_dir.is_empty() {
        ".".into()
    } else {
        s.download_dir.clone()
    });
    std::fs::create_dir_all(&dir)?;
    if TRANSCRIPTS.iter().any(|(format, _)| *format == job.format) {
        return transcript::export(job, &dir, track, cancel);
    }
    let url = format!("https://www.youtube.com/watch?v={}", job.video.id);
    if let Some(bin) = streams::ytdlp_path() {
        let fmt = ytdlp_format(&job.format);
        let res = ytdlp_download(&bin, &dir, &url, &fmt, job, &s, ytdlp_name.as_deref(), None, cancel, progress);
        return match res {
            Err(e)
                if (streams::needs_sign_in(&e.to_string()) || e.to_string().contains("bot check"))
                    && !cancel.load(Ordering::SeqCst) =>
            {
                match crate::api::web::write_cookies_file() {
                    Some(cookies) => {
                        progress(0.0, translate("Retrying…"));
                        let res = ytdlp_download(
                            &bin,
                            &dir,
                            &url,
                            &fmt,
                            job,
                            &s,
                            ytdlp_name.as_deref(),
                            Some(&cookies),
                            cancel,
                            progress,
                        );
                        let _ = std::fs::remove_file(&cookies);
                        res
                    }
                    None => Err(e),
                }
            }
            other => other,
        };
    }
    native_download(job, &dir, custom.as_deref(), cancel, progress)
}

#[allow(clippy::too_many_arguments)]
fn ytdlp_download(
    bin: &str,
    dir: &std::path::Path,
    url: &str,
    fmt: &str,
    job: &Job,
    s: &store::Settings,
    ytdlp_name: Option<&str>,
    cookies: Option<&std::path::Path>,
    cancel: &Arc<AtomicBool>,
    progress: &dyn Fn(f32, &str),
) -> anyhow::Result<String> {
    let merge_mp4 = job.format.starts_with("mp4");
    let res = match ytdlp_run(bin, dir, url, fmt, s, &[], merge_mp4, ytdlp_name, cookies, cancel, progress) {
        Err(e) if e.to_string().contains("403") && !cancel.load(Ordering::SeqCst) => {
            progress(0.0, translate("Retrying…"));
            let hls = format!("{}/{}", fmt.replace("bv*", "bv*[protocol^=m3u8]"), fmt);
            ytdlp_run(bin, dir, url, &hls, s, &[], merge_mp4, ytdlp_name, cookies, cancel, progress)
        }
        other => other,
    };
    match res {
        Err(e) if retry_with_ios(&e.to_string()) && !cancel.load(Ordering::SeqCst) => {
            progress(0.0, translate("Retrying…"));
            match ytdlp_run(
                bin,
                dir,
                url,
                fmt,
                s,
                &["--extractor-args", YTDLP_IOS],
                merge_mp4,
                ytdlp_name,
                cookies,
                cancel,
                progress,
            ) {
                Err(e2) if e2.to_string() == "cancelled" => Err(e2),
                Err(_) if !cancel.load(Ordering::SeqCst) => match streams::ios_hls_manifest(&job.video.id) {
                    Ok(manifest) => {
                        let fmt = if job.format == "single" {
                            "bv*+ba/b".to_string()
                        } else {
                            fmt.to_string()
                        };
                        let name = ytdlp_name.map(str::to_string).unwrap_or_else(|| {
                            format!(
                                "{} [{}]",
                                sanitize(&job.video.title).trim_end_matches('.').replace('%', "%%"),
                                job.video.id
                            )
                        });
                        ytdlp_run(bin, dir, &manifest, &fmt, s, &[], merge_mp4, Some(&name), cookies, cancel, progress)
                            .map_err(|e3| if e3.to_string() == "cancelled" { e3 } else { e })
                    }
                    Err(_) => Err(e),
                },
                other => other,
            }
        }
        other => other,
    }
}

pub const YTDLP_IOS: &str = "youtube:player_client=ios,android;formats=missing_pot";

pub fn retry_with_ios(err: &str) -> bool {
    let e = err.to_lowercase();
    !e.contains("cancelled")
        && (e.contains("not available")
            || e.contains("unavailable")
            || e.contains("requested format")
            || e.contains("reloaded"))
}

#[allow(clippy::too_many_arguments)]
fn ytdlp_run(
    bin: &str,
    dir: &std::path::Path,
    url: &str,
    fmt: &str,
    s: &store::Settings,
    extra: &[&str],
    merge_mp4: bool,
    name: Option<&str>,
    cookies: Option<&std::path::Path>,
    cancel: &Arc<AtomicBool>,
    progress: &dyn Fn(f32, &str),
) -> anyhow::Result<String> {
    let mut cmd = Command::new(bin);
    cmd.args(extra);
    if merge_mp4 {
        cmd.args(["--merge-output-format", "mp4"]);
    }
    if let Some(c) = cookies {
        cmd.arg("--cookies").arg(c);
    }
    cmd.args(crate::api::jsc::ytdlp_runtime_args());
    cmd.env("PYTHONIOENCODING", "utf-8");
    if let Some(p) = crate::store::proxy_setting() {
        cmd.arg("--proxy").arg(p);
    }
    if let Some(ff) = ffmpeg_path().filter(|f| f != "ffmpeg") {
        cmd.arg("--ffmpeg-location").arg(ff);
    }
    if let Some(flag) = crate::api::http::ytdlp_family_arg() {
        cmd.arg(flag);
    }
    cmd.args(["--newline", "--no-warnings", "--no-playlist", "--progress", "--progress-delta", "0.4"])
        .args([
            "--progress-template",
            "download:[dl] %(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s",
        ])
        .args(["-N", "8", "--http-chunk-size", "10M", "-f", fmt, "-o"])
        .arg(match name {
            Some(n) => dir.join(format!("{n}.%(ext)s")),
            None => dir.join("%(title).150B [%(id)s].%(ext)s"),
        })
        .args(["--print", "after_move:filepath"])
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if s.sponsorblock && ffmpeg_path().is_some() {
        cmd.args(["--sponsorblock-mark", "all"]);
    }
    let mut child = cmd.spawn()?;
    progress(0.0, translate("Getting video info…"));
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let child_pid = child.id();
    let done = Arc::new(AtomicBool::new(false));
    let done_w = done.clone();
    let cancel_w = cancel.clone();
    let watcher = std::thread::spawn(move || {
        while !done_w.load(Ordering::Acquire) {
            if cancel_w.load(Ordering::SeqCst) {
                let _ = Command::new("kill")
                    .args(["-TERM", &child_pid.to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                std::thread::sleep(std::time::Duration::from_millis(300));
                if !done_w.load(Ordering::Acquire) {
                    let _ = Command::new("kill")
                        .args(["-KILL", &child_pid.to_string()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
    let err_reader = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = std::io::Read::read_to_end(&mut BufReader::new(stderr), &mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let mut final_path = String::new();
    let (mut phase, mut last_pct) = (0u32, 0.0f32);
    let mut was_cancelled = false;
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if cancel.load(Ordering::SeqCst) {
            was_cancelled = true;
            let _ = child.kill();
            break;
        }
        if let Some(rest) = line.strip_prefix("[dl]") {
            let mut parts = rest.trim().split('|');
            let pct = parts
                .next()
                .and_then(|p| p.trim().trim_end_matches('%').parse::<f32>().ok())
                .unwrap_or(0.0);
            let speed = parts.next().unwrap_or("").trim();
            let eta = parts.next().unwrap_or("").trim();
            if pct + 20.0 < last_pct {
                phase += 1;
            }
            last_pct = pct;
            let overall = if phase == 0 {
                pct / 100.0 * 0.9
            } else {
                0.9 + pct / 100.0 * 0.1
            };
            let what = if phase == 0 { "" } else { translate("Audio, ") };
            let detail = if pct >= 100.0 {
                translate("Finishing…").to_string()
            } else {
                tf!("{0}{1}%, {2}, {3} left", what, format_args!("{:.0}", pct), speed, eta)
            };
            progress(overall.min(0.99), &detail);
        } else if !line.starts_with('[') && !line.trim().is_empty() {
            final_path = line.trim().to_string();
        }
    }
    let status = child.wait();
    done.store(true, Ordering::Release);
    let _ = watcher.join();
    let err = err_reader.join().unwrap_or_default();
    if was_cancelled || cancel.load(Ordering::SeqCst) {
        anyhow::bail!("cancelled");
    }
    let status = status?;
    if !status.success() {
        let last = err
            .lines()
            .rev()
            .find(|l| l.contains("ERROR"))
            .or(err.lines().last())
            .unwrap_or("yt-dlp failed")
            .to_string();
        if last.contains("confirm you") && last.contains("bot") {
            anyhow::bail!("YouTube asked for a bot check. Turn on \"Use IPv4 only\" in Settings -> Network, or update yt-dlp.");
        }
        anyhow::bail!("{}", last.trim_start_matches("ERROR: ").trim());
    }
    Ok(if final_path.is_empty() {
        dir.to_string_lossy().into_owned()
    } else {
        final_path
    })
}

fn native_download(
    job: &Job,
    dir: &std::path::Path,
    name: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(f32, &str),
) -> anyhow::Result<String> {
    let info = streams::get_streams(&job.video.id)?;
    let (fmt, ext) = if job.format == "audio" {
        let a = info
            .audio
            .iter()
            .find(|a| a.mime.contains("mp4"))
            .or(info.audio.first())
            .ok_or_else(|| anyhow::anyhow!("no audio stream"))?;
        (a.clone(), if a.mime.contains("mp4") { "m4a" } else { "webm" })
    } else {
        let m = info
            .muxed
            .iter()
            .max_by_key(|m| m.height)
            .ok_or_else(|| anyhow::anyhow!("no combined stream (install yt-dlp for high quality downloads)"))?;
        (m.clone(), "mp4")
    };
    let stem = name
        .map(str::to_string)
        .unwrap_or_else(|| format!("{} [{}]", sanitize(&info.title), job.video.id));
    let path = dir.join(format!("{stem}.{ext}"));
    let mut f = std::fs::File::create(&path)?;
    crate::api::http::download_to(&fmt.url, &mut f, |done, total| {
        let p = total.map(|t| done as f32 / t as f32).unwrap_or(0.0);
        progress(p, &format!("{:.1} MB", done as f64 / 1e6));
        !cancel.load(Ordering::SeqCst)
    })?;
    Ok(path.to_string_lossy().into_owned())
}

pub fn cancel(id: u64) {
    if let Some(j) = state().jobs.lock().iter().find(|j| j.id == id) {
        j.cancel.store(true, Ordering::SeqCst);
    }
    crate::events::refresh();
}

pub fn open_external(id: &str) {
    open_external_at(id, 0.0);
}

pub fn open_external_at(id: &str, time: f64) {
    let custom = store::settings_snapshot().external_player.trim().to_string();
    let id = id.to_string();
    crate::events::toast(translate("Opening in your video player…"));
    std::thread::spawn(move || match launch_external(&id, time, &custom) {
        Ok(name) => crate::events::toast(tf!("Playing in {0}. Keep Stream Tube open while it plays", name)),
        Err(e) => crate::events::toast(tf!("Couldn't open a video player: {0}", e)),
    });
}

pub fn detect_player() -> Option<(&'static str, String)> {
    let on_path = |exe: &str| -> Option<String> {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|d| d.join(exe))
            .find(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
    };
    on_path("vlc")
        .map(|p| ("VLC", p))
        .or_else(|| on_path("mpv").map(|p| ("mpv", p)))
        .or_else(|| on_path("celluloid").map(|p| ("Celluloid", p)))
}

fn launch_external(id: &str, time: f64, custom: &str) -> anyhow::Result<String> {
    let info = streams::get_streams(id)?;
    let s = store::settings_snapshot();
    let (v, a) = streams::pick_formats(&info, s.default_quality, "h264", None);
    let local = |f: &crate::api::types::StreamFormat| crate::player::proxy::local_url(&f.url, f.content_length, &f.mime);
    let live = info.is_live || (info.video.is_empty() && info.muxed.is_empty());
    let hls = info
        .hls_url
        .as_deref()
        .map(|u| crate::player::proxy::local_hls(u, s.default_quality, None));
    let (video, audio) = if live || info.hls_only {
        (hls.clone().ok_or_else(|| anyhow::anyhow!("no stream for this video"))?, None)
    } else {
        match (v, a) {
            (Some(v), a) => (local(v), a.map(local)),
            (None, Some(a)) => (local(a), None),
            _ => (
                info.muxed
                    .last()
                    .map(local)
                    .ok_or_else(|| anyhow::anyhow!("no stream for this video"))?,
                None,
            ),
        }
    };
    let start = (time > 1.0 && (info.length_secs == 0 || time + 5.0 < info.length_secs as f64)).then_some(time as u64);
    let title = info.title.clone();

    let (name, exe) = if custom.is_empty() {
        match detect_player() {
            Some((n, p)) => (n.to_string(), p),
            None => return open_with_default(&info, start),
        }
    } else {
        let n = std::path::Path::new(custom)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| custom.to_string());
        (n, custom.to_string())
    };
    let lower = exe.to_lowercase();
    let mut cmd = Command::new(&exe);
    if lower.contains("vlc") {
        if let Some(a) = &audio {
            cmd.arg(format!("--input-slave={a}"));
        }
        if let Some(t) = start {
            cmd.arg(format!("--start-time={t}"));
        }
        cmd.arg(format!("--meta-title={title}")).arg(&video);
    } else if lower.contains("celluloid") {
        if let Some(a) = &audio {
            cmd.arg(format!("--mpv-audio-file={a}"));
        }
        if let Some(t) = start {
            cmd.arg(format!("--mpv-start={t}"));
        }
        cmd.arg(&video);
    } else if lower.contains("mpv") {
        if let Some(a) = &audio {
            cmd.arg(format!("--audio-file={a}"));
        }
        if let Some(t) = start {
            cmd.arg(format!("--start={t}"));
        }
        cmd.arg(format!("--force-media-title={title}")).arg(&video);
    } else {
        let one = match (&audio, info.muxed.last()) {
            (Some(_), Some(m)) => local(m),
            _ => video.clone(),
        };
        cmd.arg(one);
    }
    cmd.spawn().map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
    Ok(name)
}

fn open_with_default(info: &crate::api::types::StreamInfo, start: Option<u64>) -> anyhow::Result<String> {
    let s = store::settings_snapshot();
    let url = if info.is_live || info.hls_only {
        info.hls_url
            .as_deref()
            .map(|u| crate::player::proxy::local_hls(u, s.default_quality, None))
    } else {
        info.muxed
            .last()
            .map(|m| crate::player::proxy::local_url(&m.url, m.content_length, &m.mime))
    }
    .ok_or_else(|| anyhow::anyhow!("this video has no stream a default player can open. Install VLC or mpv"))?;
    let mut m3u = format!("#EXTM3U\n#EXTINF:{},{}\n", info.length_secs, info.title.replace(['\n', '\r'], " "));
    if let Some(t) = start {
        m3u.push_str(&format!("#EXTVLCOPT:start-time={t}\n"));
    }
    m3u.push_str(&url);
    m3u.push('\n');
    let path = store::data_dir().join("streamtube-play.m3u");
    std::fs::write(&path, m3u)?;
    open::that(&path)?;
    Ok(translate("your default player").into())
}

pub fn remove(id: u64) {
    state()
        .jobs
        .lock()
        .retain(|j| j.id != id || matches!(j.status, JobStatus::Running | JobStatus::Queued));
    save_history();
    crate::events::refresh();
}

pub fn clear_history() {
    state()
        .jobs
        .lock()
        .retain(|j| matches!(j.status, JobStatus::Running | JobStatus::Queued));
    save_history();
    crate::events::refresh();
}

pub fn delete_file(id: u64) {
    let path = state()
        .jobs
        .lock()
        .iter()
        .find(|j| j.id == id)
        .and_then(|j| match &j.status {
            JobStatus::Done(p) => Some(p.clone()),
            _ => None,
        });
    if let Some(p) = path {
        match std::fs::remove_file(&p) {
            Ok(()) => crate::events::toast(translate("Deleted from disk")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                crate::events::toast(tf!("Could not delete: {0}", e));
                return;
            }
        }
    }
    remove(id);
}

pub fn resolve_output(path: &str, video_id: &str) -> Option<String> {
    let p = std::path::Path::new(path);
    if p.is_file() {
        return Some(path.to_string());
    }
    if matches!(p.extension().and_then(|e| e.to_str()), Some("txt" | "srt")) {
        return None;
    }
    let dir = if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent()?.to_path_buf()
    };
    let tag = format!("[{video_id}]");
    std::fs::read_dir(&dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.contains(&tag)
                && !n.ends_with(".txt")
                && !n.ends_with(".srt")
                && !n.ends_with(".part")
                && !n.ends_with(".ytdl")
                && !n.ends_with(".tmp")
        })
        .filter_map(|e| Some((e.metadata().ok()?.len(), e.path())))
        .max_by_key(|(len, _)| *len)
        .map(|(_, p)| p.to_string_lossy().into_owned())
}

pub fn open_file(path: &str) {
    let Some(path) = std::path::Path::new(path).is_file().then(|| path.to_string()).or_else(|| {
        let name = std::path::Path::new(path).file_name()?.to_string_lossy().into_owned();
        let id = name.rsplit_once('[')?.1.split_once(']')?.0.to_string();
        resolve_output(path, &id)
    }) else {
        crate::events::toast(translate("File not found (moved or deleted)"));
        return;
    };
    std::thread::spawn(move || {
        let _ = open::that(&path);
    });
}

pub fn reveal_in_folder(path: &str) {
    let target = std::path::Path::new(path);
    let dir = if target.is_dir() {
        Some(target.to_path_buf())
    } else {
        target
            .parent()
            .filter(|p| p.is_dir())
            .map(std::path::Path::to_path_buf)
    };
    let Some(dir) = dir else {
        crate::events::toast(translate("Folder not found"));
        return;
    };
    std::thread::spawn(move || {
        let _ = open::that(&dir);
    });
}

pub fn ytdlp_version_for(bin: &str) -> Option<String> {
    let out = Command::new(bin).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!v.is_empty()).then_some(v)
}

pub fn update_ytdlp() {
    let Some(bin) = streams::ytdlp_path() else {
        fetch_ytdlp();
        return;
    };
    crate::events::toast(translate("Updating yt-dlp…"));
    std::thread::spawn(move || {
        match Command::new(&bin).arg("-U").output() {
            Ok(out) if out.status.success() => {
                streams::reset_ytdlp_cache();
                TOOLS_GEN.fetch_add(1, Ordering::SeqCst);
                crate::events::refresh();
                crate::events::toast(translate("yt-dlp updated"));
            }
            Ok(out) => {
                let msg = String::from_utf8_lossy(&out.stderr);
                let line = msg.lines().last().unwrap_or("update failed");
                crate::events::toast(tf!("yt-dlp update failed: {0}", line));
            }
            Err(e) => {
                crate::events::toast(tf!("yt-dlp update failed: {0}", e));
            }
        }
    });
}

pub fn summary() -> (usize, f32) {
    let jobs = state().jobs.lock();
    let active: Vec<&Job> = jobs
        .iter()
        .filter(|j| matches!(j.status, JobStatus::Queued | JobStatus::Running))
        .collect();
    if active.is_empty() {
        return (0, 0.0);
    }
    let p = active.iter().map(|j| j.progress).sum::<f32>() / active.len() as f32;
    (active.len(), p)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    video: VideoItem,
    format: String,
    path: Option<String>,
    error: Option<String>,
}

const HISTORY_KEY: &str = "download_history";

fn save_history() {
    let jobs = state().jobs.lock().clone();
    let saved: Vec<Saved> = jobs
        .iter()
        .filter_map(|j| match &j.status {
            JobStatus::Done(p) => Some(Saved {
                video: j.video.clone(),
                format: j.format.clone(),
                path: Some(p.clone()),
                error: None,
            }),
            JobStatus::Failed(e) => Some(Saved {
                video: j.video.clone(),
                format: j.format.clone(),
                path: None,
                error: Some(e.clone()),
            }),
            _ => None,
        })
        .collect();
    if let Ok(s) = serde_json::to_string(&saved) {
        store::kv_set(HISTORY_KEY, &s);
    }
}

pub fn load_history() {
    let Some(raw) = store::kv_get(HISTORY_KEY) else { return };
    let Ok(saved) = serde_json::from_str::<Vec<Saved>>(&raw) else { return };
    let st = state();
    let mut jobs = st.jobs.lock();
    for s in saved {
        let id = st.next.fetch_add(1, Ordering::SeqCst) + 1;
        jobs.push(Job {
            id,
            video: s.video,
            format: s.format,
            status: match (s.path, s.error) {
                (Some(p), _) => JobStatus::Done(p),
                (None, e) => JobStatus::Failed(e.unwrap_or_default()),
            },
            progress: 1.0,
            detail: String::new(),
            cancel: Arc::new(AtomicBool::new(false)),
        });
    }
}

struct ToolsPending {
    ytdlp: Vec<(VideoItem, String)>,
    ffmpeg: Vec<(VideoItem, String)>,
}

static FFMPEG_FETCHING: AtomicBool = AtomicBool::new(false);
static TOOLS_PENDING: Mutex<ToolsPending> = Mutex::new(ToolsPending {
    ytdlp: Vec::new(),
    ffmpeg: Vec::new(),
});

const FFMPEG_ASSET: (&str, &str, &str) = (
    "yt-dlp/FFmpeg-Builds",
    "tags/latest",
    "ffmpeg-master-latest-linux64-gpl.tar.xz",
);

pub const FFMPEG_SIZE: &str = "158 MB";
pub const YTDLP_SIZE: &str = "41 MB";

static FFMPEG_PCT: AtomicU32 = AtomicU32::new(IDLE);
static YTDLP_PCT: AtomicU32 = AtomicU32::new(IDLE);
const IDLE: u32 = u32::MAX;
const UNPACKING: u32 = 1000;
static TOOLS_GEN: AtomicU64 = AtomicU64::new(0);

pub enum ToolFetch {
    Downloading(u32),
    Unpacking,
}

fn fetch_state(a: &AtomicU32) -> Option<ToolFetch> {
    match a.load(Ordering::SeqCst) {
        IDLE => None,
        UNPACKING => Some(ToolFetch::Unpacking),
        n => Some(ToolFetch::Downloading(n.min(100))),
    }
}

pub fn ffmpeg_fetch() -> Option<ToolFetch> {
    fetch_state(&FFMPEG_PCT)
}

pub fn ytdlp_fetch() -> Option<ToolFetch> {
    fetch_state(&YTDLP_PCT)
}

pub fn tools_generation() -> u64 {
    TOOLS_GEN.load(Ordering::SeqCst)
}

#[cfg(test)]
fn download_github_asset((repo, release, name): (&str, &str, &str), dest: &std::path::Path) -> anyhow::Result<()> {
    download_github_asset_progress((repo, release, name), dest, None)
}

fn file_sha256(path: &std::path::Path) -> anyhow::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn download_github_asset_progress(
    (repo, release, name): (&str, &str, &str),
    dest: &std::path::Path,
    pct: Option<&AtomicU32>,
) -> anyhow::Result<()> {
    let rel = crate::api::http::get_json(&format!("https://api.github.com/repos/{repo}/releases/{release}"))?;
    let asset = rel
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|a| a.iter().find(|x| x.get("name").and_then(|n| n.as_str()) == Some(name)))
        .ok_or_else(|| anyhow::anyhow!("{name} is not in the latest release"))?;
    let url = asset
        .get("browser_download_url")
        .and_then(|u| u.as_str())
        .filter(|u| u.starts_with(&format!("https://github.com/{repo}/releases/download/")));
    let sha = asset
        .get("digest")
        .and_then(|d| d.as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::to_ascii_lowercase);
    let (Some(url), Some(sha)) = (url, sha) else {
        anyhow::bail!("GitHub gave no checksum for {name}")
    };
    {
        let mut f = std::fs::File::create(dest)?;
        let size = asset.get("size").and_then(|s| s.as_u64());
        crate::api::http::download_to(url, &mut f, |done, total| {
            if let (Some(p), Some(t)) = (pct, total.or(size).filter(|t| *t > 0)) {
                let next = ((done * 100) / t).min(100) as u32;
                if p.swap(next, Ordering::SeqCst) != next {
                    crate::events::refresh();
                }
            }
            true
        })?;
    }
    if file_sha256(dest)? != sha {
        let _ = std::fs::remove_file(dest);
        anyhow::bail!("the downloaded {name} doesn't match its checksum");
    }
    Ok(())
}

fn ffmpeg_dir() -> std::path::PathBuf {
    store::data_dir().join("ffmpeg")
}

pub fn ffmpeg_path() -> Option<String> {
    let exe = "ffmpeg";
    let mut cands = vec![ffmpeg_dir().join(exe)];
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        cands.push(d.join(exe));
        cands.push(d.join("ffmpeg").join(exe));
    }
    if let Some(p) = cands.into_iter().find(|p| p.is_file()) {
        return Some(p.to_string_lossy().into_owned());
    }
    static ON_PATH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on_path = *ON_PATH.get_or_init(|| {
        Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    });
    on_path.then(|| "ffmpeg".to_string())
}

pub fn fetch_ffmpeg() {
    if FFMPEG_FETCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    FFMPEG_PCT.store(0, Ordering::SeqCst);
    crate::events::toast(translate("Downloading FFmpeg…"));
    std::thread::spawn(|| {
        let res = (|| -> anyhow::Result<()> {
            let dir = ffmpeg_dir();
            let tmp = store::data_dir().join("ffmpeg-download");
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp)?;
            let archive = tmp.join(FFMPEG_ASSET.2);
            download_github_asset_progress(FFMPEG_ASSET, &archive, Some(&FFMPEG_PCT))?;
            FFMPEG_PCT.store(UNPACKING, Ordering::SeqCst);
            crate::events::refresh();
            if !Command::new("tar").arg("-xJf").arg(&archive).arg("-C").arg(&tmp).status()?.success() {
                anyhow::bail!("could not unpack FFmpeg");
            }
            let bin = std::fs::read_dir(&tmp)?
                .filter_map(Result::ok)
                .map(|e| e.path().join("bin"))
                .find(|p| p.join("ffmpeg").is_file())
                .ok_or_else(|| anyhow::anyhow!("ffmpeg not found in the archive"))?;
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir)?;
            for e in std::fs::read_dir(&bin)?.filter_map(Result::ok) {
                if e.file_name().to_string_lossy().starts_with("ffplay") {
                    continue;
                }
                let to = dir.join(e.file_name());
                std::fs::copy(e.path(), &to)?;
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))?;
            }
            let _ = std::fs::remove_dir_all(&tmp);
            Ok(())
        })();
        let pending: Vec<_> = {
            let mut lock = TOOLS_PENDING.lock();
            FFMPEG_FETCHING.store(false, Ordering::SeqCst);
            FFMPEG_PCT.store(IDLE, Ordering::SeqCst);
            TOOLS_GEN.fetch_add(1, Ordering::SeqCst);
            std::mem::take(&mut lock.ffmpeg)
        };
        crate::events::refresh();
        match res {
            Ok(()) => {
                crate::events::toast(translate("FFmpeg is ready"));
                start_items(
                    pending
                        .into_iter()
                        .map(|(v, f)| (v, Some(f), None))
                        .collect(),
                );
            }
            Err(e) => crate::events::toast(tf!("FFmpeg download failed: {0}", e)),
        }
    });
}

static YTDLP_FETCHING: AtomicBool = AtomicBool::new(false);
const YTDLP_ASSET: (&str, &str, &str) = ("yt-dlp/yt-dlp", "latest", "yt-dlp_linux");

pub fn fetch_ytdlp() {
    if YTDLP_FETCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    YTDLP_PCT.store(0, Ordering::SeqCst);
    crate::events::toast(translate("Downloading yt-dlp…"));
    std::thread::spawn(|| {
        let res = (|| -> anyhow::Result<()> {
            let dest = store::data_dir().join("yt-dlp");
            let tmp = store::data_dir().join("yt-dlp.part");
            download_github_asset_progress(YTDLP_ASSET, &tmp, Some(&YTDLP_PCT))?;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
            let _ = std::fs::remove_file(&dest);
            std::fs::rename(&tmp, &dest)?;
            streams::reset_ytdlp_cache();
            if streams::ytdlp_path().is_none() {
                anyhow::bail!("the downloaded yt-dlp does not run");
            }
            Ok(())
        })();
        let pending: Vec<_> = {
            let mut lock = TOOLS_PENDING.lock();
            YTDLP_FETCHING.store(false, Ordering::SeqCst);
            YTDLP_PCT.store(IDLE, Ordering::SeqCst);
            TOOLS_GEN.fetch_add(1, Ordering::SeqCst);
            std::mem::take(&mut lock.ytdlp)
        };
        crate::events::refresh();
        match res {
            Ok(()) => {
                crate::events::toast(translate("yt-dlp is ready"));
                start_items(
                    pending
                        .into_iter()
                        .map(|(v, f)| (v, Some(f), None))
                        .collect(),
                );
            }
            Err(e) => crate::events::toast(tf!("yt-dlp download failed: {0}", e)),
        }
    });
}

#[cfg(test)]
mod fetch_tests {
    #[::core::prelude::v1::test]
    #[ignore]
    fn verified_download() {
        let p = std::env::temp_dir().join("st-ytdlp-test");
        super::download_github_asset(super::YTDLP_ASSET, &p).unwrap();
        assert!(std::fs::metadata(&p).unwrap().len() > 1_000_000);
        let _ = std::fs::remove_file(&p);
    }
}

#[cfg(test)]
mod format_tests {
    #[test]
    fn the_mp4_choice_prefers_h264_and_aac() {
        let f = super::ytdlp_format("mp4");
        assert!(f.starts_with("bv*[height<=1080][vcodec^=avc1][ext=mp4]+ba[acodec^=mp4a][ext=m4a]"));
        assert!(f.ends_with("/b[height<=1080][ext=mp4]"), "{f}");
    }

    #[test]
    fn the_smaller_mp4_choices_keep_the_codecs_and_the_container() {
        let f = super::ytdlp_format("mp4-720");
        assert!(
            f.starts_with("bv*[height<=720][vcodec^=avc1][ext=mp4]+ba[acodec^=mp4a][ext=m4a]"),
            "{f}"
        );
        assert!(f.ends_with("/b[height<=720][ext=mp4]"), "{f}");
    }

    #[test]
    fn claim_slot_caps_concurrency_at_three_and_honors_cancel() {
        use super::{ClaimSlot, Job, JobStatus, claim_slot};
        use crate::api::types::VideoItem;
        use parking_lot::Mutex;
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        let jobs = Mutex::new(
            (1..=5)
                .map(|id| Job {
                    id,
                    video: VideoItem::default(),
                    format: "mp4".into(),
                    status: JobStatus::Queued,
                    progress: 0.0,
                    detail: String::new(),
                    cancel: Arc::new(AtomicBool::new(false)),
                })
                .collect::<Vec<_>>(),
        );
        let cancel_off = AtomicBool::new(false);
        let cancel_on = AtomicBool::new(true);

        assert_eq!(claim_slot(&jobs, 1, &cancel_off), ClaimSlot::Claimed);
        assert_eq!(claim_slot(&jobs, 2, &cancel_off), ClaimSlot::Claimed);
        assert_eq!(claim_slot(&jobs, 3, &cancel_off), ClaimSlot::Claimed);
        assert_eq!(claim_slot(&jobs, 4, &cancel_off), ClaimSlot::Busy);
        assert_eq!(claim_slot(&jobs, 5, &cancel_on), ClaimSlot::Cancelled);
        assert_eq!(jobs.lock()[4].status, JobStatus::Cancelled);

        jobs.lock()[0].status = JobStatus::Done("/tmp/done.mp4".into());
        assert_eq!(claim_slot(&jobs, 4, &cancel_off), ClaimSlot::Claimed);
    }

    #[test]
    fn every_quality_choice_is_capped_at_the_height_in_its_name() {
        for (id, height) in [
            ("1080", 1080),
            ("mp4", 1080),
            ("mp4-720", 720),
            ("mp4-480", 480),
            ("mp4-360", 360),
            ("720", 720),
            ("480", 480),
        ] {
            let f = super::ytdlp_format(id);
            assert!(f.contains(&format!("height<={height}")), "{id}: {f}");
        }
    }

    #[test]
    fn the_quality_choices_keep_their_selectors() {
        assert_eq!(super::ytdlp_format("best"), "bv*+ba/b");
        assert_eq!(super::ytdlp_format("720"), "bv*[height<=720]+ba/b[height<=720]/b");
        assert_eq!(super::ytdlp_format("audio"), "bestaudio[ext=m4a]/bestaudio");
    }
}

#[cfg(test)]
mod name_tests {
    use crate::api::types::VideoItem;

    #[test]
    fn fills_in_the_file_name_template() {
        let v = VideoItem {
            id: "e_04ZrNroTo".into(),
            title: "A/B: test?".into(),
            channel_name: "Chan".into(),
            ..Default::default()
        };
        assert_eq!(super::custom_name(&v, ""), None);
        assert_eq!(super::custom_name(&v, "  "), None);
        assert_eq!(
            super::custom_name(&v, "{channel} - {title} ({id})").as_deref(),
            Some("Chan - A_B_ test_ (e_04ZrNroTo)")
        );
        assert_eq!(
            super::custom_name(&v, "{title}...").as_deref(),
            Some("A_B_ test_")
        );
    }

    #[test]
    fn merge_download_prompt_batches_same_tool_prompts() {
        use super::{DownloadPrompt, merge_download_prompt};

        let mut modal = None;
        let v1 = VideoItem {
            id: "v1".into(),
            ..Default::default()
        };
        let v2 = VideoItem {
            id: "v2".into(),
            ..Default::default()
        };
        merge_download_prompt(
            &mut modal,
            DownloadPrompt::NeedYtdlp {
                items: vec![(v1, "1080".into())],
            },
        );
        merge_download_prompt(
            &mut modal,
            DownloadPrompt::NeedYtdlp {
                items: vec![(v2, "720".into())],
            },
        );
        match modal {
            Some(crate::ui::state::Modal::DownloadPrompt(DownloadPrompt::NeedYtdlp { items })) => {
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].0.id, "v1");
                assert_eq!(items[1].0.id, "v2");
            }
            _ => panic!("expected merged NeedYtdlp prompt"),
        }
    }
}
