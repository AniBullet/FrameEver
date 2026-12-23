use super::*;

const PLAYABLE_MP4: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../video-decode/tests/fixtures/h264-no-reordering.mp4"
));

fn output_path(files: &RecordingFiles<'_>) -> Option<PathBuf> {
    files.last_output.as_ref().map(|output| output.path.clone())
}

fn succeeded(action: &Action) -> ActionResult {
    ActionResult {
        action: action.clone(),
        success: true,
        error: None,
    }
}

fn export_action() -> Action {
    Action::Export {
        profile: ExportProfile {
            format: ExportFormat::Mp4,
            fps: 30,
            resolution_base: frameever_project::XY { x: 1920, y: 1080 },
            compression: Some(AutomationExportCompression::Web),
            preset_name: None,
        },
        destination: ExportDestination::ProjectFolder,
    }
}

fn save_action(dir: &Path) -> Action {
    Action::SaveToLocation {
        dir: dir.to_string_lossy().to_string(),
        filename_template: None,
    }
}

fn published_video(root: &Path) -> PathBuf {
    let video = root.join("Quick take.mp4");
    std::fs::write(&video, PLAYABLE_MP4).unwrap();
    video
}

fn profile(format: ExportFormat) -> ExportProfile {
    ExportProfile {
        format,
        fps: 30,
        resolution_base: frameever_project::XY { x: 1920, y: 1080 },
        compression: None,
        preset_name: None,
    }
}

#[test]
fn delete_is_refused_without_a_successful_verified_action_before_it() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("rec.ever");
    std::fs::create_dir(&project).unwrap();
    let outside = root.path().join("rec.mp4");
    std::fs::write(&outside, PLAYABLE_MP4).unwrap();
    let export = export_action();

    assert!(verify_before_delete(&project, None, Some(&outside), None, None).is_err());

    let notify = Action::Notify {
        title_template: "t".into(),
        body_template: "b".into(),
    };
    let error = verify_before_delete(
        &project,
        Some(&succeeded(&notify)),
        Some(&outside),
        None,
        None,
    )
    .unwrap_err();
    assert!(error.contains("notify"), "{error}");

    let failed = ActionResult {
        success: false,
        ..succeeded(&export)
    };
    let error =
        verify_before_delete(&project, Some(&failed), Some(&outside), None, None).unwrap_err();
    assert!(error.contains("did not succeed"), "{error}");

    assert!(verify_before_delete(&project, Some(&succeeded(&export)), None, None, None).is_err());

    assert_eq!(
        verify_before_delete(
            &project,
            Some(&succeeded(&export)),
            Some(&outside),
            None,
            None
        ),
        Ok(())
    );
    let save = save_action(root.path());
    let written = file_fingerprint(&outside).unwrap();
    assert_eq!(
        verify_before_delete(
            &project,
            Some(&succeeded(&save)),
            Some(&outside),
            Some(&outside),
            Some(&written)
        ),
        Ok(())
    );
}

#[test]
fn delete_is_refused_when_the_export_is_not_playable_or_the_copy_is_short() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("rec.ever");
    std::fs::create_dir(&project).unwrap();
    let export = export_action();

    let truncated = root.path().join("truncated.mp4");
    std::fs::write(&truncated, &PLAYABLE_MP4[..24]).unwrap();
    let error = verify_before_delete(
        &project,
        Some(&succeeded(&export)),
        Some(&truncated),
        None,
        None,
    )
    .unwrap_err();
    assert!(error.contains("not a playable video"), "{error}");

    let text = root.path().join("notes.mp4");
    std::fs::write(&text, b"not a video at all").unwrap();
    let error = verify_before_delete(&project, Some(&succeeded(&export)), Some(&text), None, None)
        .unwrap_err();
    assert!(error.contains("not a playable video"), "{error}");

    let source = root.path().join("original.png");
    std::fs::write(&source, b"0123456789").unwrap();
    let short = root.path().join("copy.png");
    std::fs::write(&short, b"01234").unwrap();
    let save = save_action(root.path());
    let written = file_fingerprint(&short).unwrap();
    let error = verify_before_delete(
        &project,
        Some(&succeeded(&save)),
        Some(&short),
        Some(&source),
        Some(&written),
    )
    .unwrap_err();
    assert!(error.contains("5 bytes but the original is 10"), "{error}");
    assert!(
        verify_before_delete(
            &project,
            Some(&succeeded(&save)),
            Some(&short),
            None,
            Some(&written)
        )
        .is_err()
    );
}

#[test]
fn delete_is_refused_when_the_output_is_missing_empty_or_inside_the_recording() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("rec.ever");
    std::fs::create_dir_all(project.join("output")).unwrap();
    let export = export_action();

    let missing = root.path().join("missing.mp4");
    let error = verify_before_delete(
        &project,
        Some(&succeeded(&export)),
        Some(&missing),
        None,
        None,
    )
    .unwrap_err();
    assert!(error.contains("could not be checked"), "{error}");

    let empty = root.path().join("empty.mp4");
    std::fs::write(&empty, b"").unwrap();
    let error = verify_before_delete(
        &project,
        Some(&succeeded(&export)),
        Some(&empty),
        None,
        None,
    )
    .unwrap_err();
    assert!(error.contains("missing or empty"), "{error}");

    let a_directory = root.path().join("folder.mp4");
    std::fs::create_dir(&a_directory).unwrap();
    assert!(
        verify_before_delete(
            &project,
            Some(&succeeded(&export)),
            Some(&a_directory),
            None,
            None
        )
        .is_err()
    );

    let inside = project.join("output").join("result.mp4");
    std::fs::write(&inside, PLAYABLE_MP4).unwrap();
    let error = verify_before_delete(
        &project,
        Some(&succeeded(&export)),
        Some(&inside),
        None,
        None,
    )
    .unwrap_err();
    assert!(error.contains("inside the folder"), "{error}");
}

#[tokio::test]
async fn save_to_location_copies_the_capture_and_is_what_delete_checks() {
    let root = tempfile::tempdir().unwrap();
    let bundle = root.path().join("shot.ever");
    std::fs::create_dir(&bundle).unwrap();
    let image = bundle.join("original.png");
    std::fs::write(&image, b"png bytes").unwrap();
    let destination = root.path().join("saved");
    let ctx = TriggerContext::new()
        .with_project_path(bundle.clone())
        .with_image_path(image.clone())
        .with_window_title("Notes/Plan: Q4".to_string());

    let mut host = RecordingFiles::new(&ctx);
    host.save(&destination.to_string_lossy(), Some("{window}.png"))
        .await
        .unwrap();
    let saved = destination.join("Notes_Plan_ Q4.png");
    assert_eq!(std::fs::read(&saved).unwrap(), b"png bytes");
    assert_eq!(output_path(&host).as_deref(), Some(saved.as_path()));
    let save = save_action(&destination);
    assert_eq!(host.check_delete(Some(&succeeded(&save))), Ok(()));

    let mut into_bundle = RecordingFiles::new(&ctx);
    into_bundle
        .save(&bundle.join("copies").to_string_lossy(), None)
        .await
        .unwrap();
    assert!(into_bundle.check_delete(Some(&succeeded(&save))).is_err());

    let without_source = TriggerContext::new().with_project_path(bundle);
    let mut no_source = RecordingFiles::new(&without_source);
    assert!(
        no_source
            .save(&destination.to_string_lossy(), None)
            .await
            .is_err()
    );
    assert_eq!(output_path(&no_source), None);
}

#[tokio::test]
async fn saving_onto_the_capture_itself_never_truncates_it() {
    let root = tempfile::tempdir().unwrap();
    let bundle = root.path().join("shot.ever");
    std::fs::create_dir(&bundle).unwrap();
    let image = bundle.join("original.png");
    std::fs::write(&image, b"png bytes").unwrap();
    let ctx = TriggerContext::new()
        .with_project_path(bundle.clone())
        .with_image_path(image.clone());
    let mut host = RecordingFiles::new(&ctx);

    host.save(&bundle.to_string_lossy(), None).await.unwrap();
    assert_eq!(std::fs::read(&image).unwrap(), b"png bytes");

    let aliases = root.path().join("aliases");
    std::fs::create_dir(&aliases).unwrap();
    std::fs::hard_link(&image, aliases.join("original.png")).unwrap();
    host.save(&aliases.to_string_lossy(), None).await.unwrap();
    assert_eq!(std::fs::read(&image).unwrap(), b"png bytes");

    #[cfg(unix)]
    {
        let links = root.path().join("links");
        std::fs::create_dir(&links).unwrap();
        std::os::unix::fs::symlink(&image, links.join("original.png")).unwrap();
        host.save(&links.to_string_lossy(), None).await.unwrap();
        assert_eq!(std::fs::read(&image).unwrap(), b"png bytes");
        let save = save_action(&links);
        assert!(
            host.check_delete(Some(&succeeded(&save))).is_err(),
            "a link back into the capture is not a copy"
        );
    }
}

#[tokio::test]
async fn a_second_save_never_overwrites_the_first() {
    let root = tempfile::tempdir().unwrap();
    let saved = root.path().join("saved");
    let mut copies = Vec::new();
    for (index, bytes) in [b"first capture".as_slice(), b"second"]
        .into_iter()
        .enumerate()
    {
        let bundle = root.path().join(format!("shot-{index}.ever"));
        std::fs::create_dir(&bundle).unwrap();
        let image = bundle.join("original.png");
        std::fs::write(&image, bytes).unwrap();
        let ctx = TriggerContext::new()
            .with_project_path(bundle.clone())
            .with_image_path(image.clone());
        let mut host = RecordingFiles::new(&ctx);
        host.save(&saved.to_string_lossy(), None).await.unwrap();
        let save = save_action(&saved);
        assert_eq!(host.check_delete(Some(&succeeded(&save))), Ok(()));
        copies.push(output_path(&host).unwrap());
    }
    assert_eq!(
        copies,
        vec![saved.join("original.png"), saved.join("original_2.png")]
    );
    assert_eq!(std::fs::read(&copies[0]).unwrap(), b"first capture");
    assert_eq!(std::fs::read(&copies[1]).unwrap(), b"second");
}

#[tokio::test]
async fn delete_is_refused_when_the_saved_copy_is_not_the_one_this_run_wrote() {
    let root = tempfile::tempdir().unwrap();
    let bundle = root.path().join("shot.ever");
    std::fs::create_dir(&bundle).unwrap();
    let image = bundle.join("original.png");
    std::fs::write(&image, b"png bytes").unwrap();
    let saved = root.path().join("saved");
    let ctx = TriggerContext::new()
        .with_project_path(bundle.clone())
        .with_image_path(image.clone());
    let save = save_action(&saved);
    let check = |host: &RecordingFiles<'_>| host.check_delete(Some(&succeeded(&save)));

    let mut replaced = RecordingFiles::new(&ctx);
    replaced.save(&saved.to_string_lossy(), None).await.unwrap();
    let copy = output_path(&replaced).unwrap();
    let other = root.path().join("other.png");
    std::fs::write(&other, b"png bytes").unwrap();
    let copy_modified = std::fs::metadata(&copy).unwrap().modified().unwrap();
    std::fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_modified(copy_modified)
        .unwrap();
    std::fs::rename(&other, &copy).unwrap();
    let error = check(&replaced).unwrap_err();
    assert!(
        error.contains("changed after this rule saved it"),
        "{error}"
    );

    let mut edited = RecordingFiles::new(&ctx);
    edited.save(&saved.to_string_lossy(), None).await.unwrap();
    std::fs::write(output_path(&edited).unwrap(), b"png bytes and more").unwrap();
    assert!(check(&edited).is_err());

    let mut unwritten = RecordingFiles::new(&ctx);
    unwritten.last_output = Some(Output {
        path: copy,
        written: None,
    });
    let error = check(&unwritten).unwrap_err();
    assert!(error.contains("not written by this rule"), "{error}");
}

#[tokio::test]
async fn unused_names_count_up_past_files_folders_and_links() {
    let root = tempfile::tempdir().unwrap();
    let wanted = root.path().join("clip.mp4");
    std::fs::write(&wanted, b"earlier export").unwrap();
    std::fs::create_dir(root.path().join("clip_2.mp4")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.path().join("nowhere"), root.path().join("clip_3.mp4"))
        .unwrap();
    let reserved = reserve_unused_path(&wanted).await.unwrap();
    #[cfg(unix)]
    assert_eq!(reserved, root.path().join("clip_4.mp4"));
    #[cfg(not(unix))]
    assert_eq!(reserved, root.path().join("clip_3.mp4"));
    assert_eq!(std::fs::read(&wanted).unwrap(), b"earlier export");
    assert_eq!(std::fs::metadata(&reserved).unwrap().len(), 0);
    assert_eq!(
        numbered_path(Path::new("/saved/README"), 2),
        PathBuf::from("/saved/README_3")
    );
}

#[tokio::test]
async fn a_folder_left_blank_or_relative_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let image = root.path().join("original.png");
    std::fs::write(&image, b"png bytes").unwrap();
    let ctx = TriggerContext::new().with_image_path(image);
    let mut host = RecordingFiles::new(&ctx);
    for dir in ["", "  ", "relative/folder"] {
        assert_eq!(
            host.save(dir, None).await,
            Err("Choose a folder for this action".to_string())
        );
        assert_eq!(output_path(&host), None);
    }

    let project = root.path().join("rec.ever");
    std::fs::create_dir(&project).unwrap();
    let ctx = TriggerContext::new().with_project_path(project);
    let error = RecordingFiles::new(&ctx)
        .export(
            &profile(ExportFormat::Mp4),
            &ExportDestination::CustomPath {
                dir: "exports".into(),
            },
            root.path(),
        )
        .await
        .unwrap_err();
    assert_eq!(error, "Choose a folder for this action");
}

#[test]
fn export_destination_and_compression_match_the_previous_app() {
    let project = Path::new("/recordings/My Recording.ever");
    assert_eq!(
        export_output_path(
            project,
            ExportFormat::Mp4,
            &ExportDestination::ProjectFolder
        ),
        None
    );
    assert_eq!(
        export_output_path(
            project,
            ExportFormat::Gif,
            &ExportDestination::CustomPath {
                dir: "/exports".into()
            }
        ),
        Some(PathBuf::from("/exports/My Recording.gif"))
    );
    assert_eq!(
        export_output_path(
            project,
            ExportFormat::Mov,
            &ExportDestination::CustomPath {
                dir: "/exports".into()
            }
        ),
        Some(PathBuf::from("/exports/My Recording.mov"))
    );
    assert!(matches!(
        export_compression(None),
        frameever_export::mp4::ExportCompression::Web
    ));
    assert!(matches!(
        export_compression(Some(AutomationExportCompression::Potato)),
        frameever_export::mp4::ExportCompression::Potato
    ));
    assert!(matches!(
        export_compression(Some(AutomationExportCompression::Maximum)),
        frameever_export::mp4::ExportCompression::Maximum
    ));
    assert!(matches!(
        export_compression(Some(AutomationExportCompression::Social)),
        frameever_export::mp4::ExportCompression::Social
    ));
}

#[test]
fn a_published_video_is_an_existing_recording_until_it_is_gone() {
    let root = tempfile::tempdir().unwrap();
    let video = published_video(root.path());
    let ctx = TriggerContext::new().with_project_path(video.clone());

    assert_eq!(existing_recording(&ctx, "missing"), Ok(&video));

    std::fs::remove_file(&video).unwrap();
    assert_eq!(
        existing_recording(&ctx, "missing"),
        Err("The recording no longer exists".to_string())
    );
}

#[tokio::test]
async fn exporting_a_published_video_to_mp4_copies_it_or_leaves_it_in_place() {
    let root = tempfile::tempdir().unwrap();
    let video = published_video(root.path());
    let shared = root.path().join("shared");
    let destination = ExportDestination::CustomPath {
        dir: shared.to_string_lossy().to_string(),
    };

    let ctx = TriggerContext::new().with_project_path(video.clone());
    let mut host = RecordingFiles::new(&ctx);
    host.export(&profile(ExportFormat::Mp4), &destination, &shared)
        .await
        .unwrap();
    let copy = output_path(&host).unwrap();
    assert_eq!(copy, shared.join("Quick take.mp4"));
    assert_eq!(std::fs::read(&copy).unwrap(), PLAYABLE_MP4);

    host.export(&profile(ExportFormat::Mp4), &destination, &shared)
        .await
        .unwrap();
    assert_eq!(output_path(&host).unwrap(), shared.join("Quick take_2.mp4"));

    host.export(
        &profile(ExportFormat::Mp4),
        &ExportDestination::ProjectFolder,
        &shared,
    )
    .await
    .unwrap();
    assert_eq!(output_path(&host).unwrap(), video);
    assert_eq!(std::fs::read(&video).unwrap(), PLAYABLE_MP4);
}

#[tokio::test]
async fn exporting_a_published_video_as_mov_or_when_it_is_gone_fails_without_a_trace() {
    let root = tempfile::tempdir().unwrap();
    let video = published_video(root.path());
    let shared = root.path().join("shared");
    let destination = ExportDestination::CustomPath {
        dir: shared.to_string_lossy().to_string(),
    };
    let ctx = TriggerContext::new().with_project_path(video.clone());
    let mut host = RecordingFiles::new(&ctx);

    let error = host
        .export(&profile(ExportFormat::Mov), &destination, &shared)
        .await
        .unwrap_err();
    assert!(error.contains("MP4 or GIF"), "{error}");
    assert_eq!(output_path(&host), None);

    std::fs::remove_file(&video).unwrap();
    let error = host
        .export(&profile(ExportFormat::Mp4), &destination, &shared)
        .await
        .unwrap_err();
    assert_eq!(error, "The recording no longer exists");
}

#[test]
fn delete_after_a_published_video_is_copied_out_is_allowed_and_never_after_an_in_place_export() {
    let root = tempfile::tempdir().unwrap();
    let video = published_video(root.path());
    let shared = root.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let copy = shared.join("Quick take.mp4");
    std::fs::write(&copy, PLAYABLE_MP4).unwrap();
    let export = export_action();

    assert_eq!(
        verify_before_delete(&video, Some(&succeeded(&export)), Some(&copy), None, None),
        Ok(())
    );
    let error = verify_before_delete(&video, Some(&succeeded(&export)), Some(&video), None, None)
        .unwrap_err();
    assert!(
        error.contains("inside the folder that would be deleted"),
        "{error}"
    );
}

#[tokio::test]
async fn a_published_video_becomes_a_numbered_gif_and_a_broken_one_leaves_nothing() {
    let root = tempfile::tempdir().unwrap();
    let video = published_video(root.path());
    let exports = root.path().join("Exports");
    let ctx = TriggerContext::new().with_project_path(video.clone());
    let mut files = RecordingFiles::new(&ctx);
    let mut saved = Vec::new();
    for _ in 0..2 {
        files
            .export(
                &profile(ExportFormat::Gif),
                &ExportDestination::ProjectFolder,
                &exports,
            )
            .await
            .unwrap();
        saved.push(output_path(&files).unwrap());
    }
    assert_eq!(
        saved,
        [
            exports.join("Quick take.gif"),
            exports.join("Quick take_2.gif")
        ]
    );
    assert!(std::fs::read(&saved[1]).unwrap().starts_with(b"GIF89a"));

    std::fs::write(&video, b"not a video").unwrap();
    let failed = files
        .export(
            &profile(ExportFormat::Gif),
            &ExportDestination::ProjectFolder,
            &exports,
        )
        .await;
    assert!(failed.is_err());
    assert_eq!(output_path(&files), None);
    assert_eq!(std::fs::read_dir(&exports).unwrap().count(), 2);
}

#[tokio::test]
async fn a_copy_under_the_compressed_name_does_not_allow_the_delete() {
    let root = tempfile::tempdir().unwrap();
    let video = published_video(root.path());
    let ctx = TriggerContext::for_recording(&video, crate::AutomationRecordingMode::Instant);
    let mut files = RecordingFiles::new(&ctx);
    files
        .save(
            &root.path().to_string_lossy(),
            Some("Quick take_compressed.mp4"),
        )
        .await
        .unwrap();

    let error = files
        .check_delete(Some(&succeeded(&save_action(root.path()))))
        .unwrap_err();
    assert!(error.contains("deleted together"), "{error}");
}

#[test]
fn a_reserved_name_is_released_when_the_export_was_saved_under_another() {
    let folder = tempfile::tempdir().unwrap();
    let reserved = folder.path().join("Name.mp4");
    let saved = folder.path().join("Name (1).mp4");
    std::fs::write(&reserved, b"").unwrap();
    std::fs::write(&saved, b"video").unwrap();

    ReservedOutput(Some(reserved.clone())).keep_if_written(&saved);
    assert!(!reserved.exists());
    assert!(saved.exists());

    ReservedOutput(Some(saved.clone())).keep_if_written(&saved);
    assert!(saved.exists());
}
