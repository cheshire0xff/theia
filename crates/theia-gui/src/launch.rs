//! Starting one of Theia's plugins or a tool on an image, as a menu's row
//! or the plugin dialog asks: what the dialog chose is saved for the next
//! time, and the run starts, writing next to the image or into the
//! temporary folder, or its notice says why it can't. For a tool that takes
//! only some images, one Theia hasn't read yet is read first (since
//! 2026-12-28); Theia's own plugins read theirs anyway, and refuse it
//! themselves. This needs no window, so tests start runs as the views do.

use std::path::{Path, PathBuf};

use theia_plugins::Values;
use tracing::info;

use crate::accepts::{Accepts, Kind};
use crate::builtins::Plugin;
use crate::loader;
use crate::remembered::{self, Remembered};
use crate::runs::Runs;
use crate::temp_folder::{Destination, WriteTo};
use crate::tools::{self, ToolId, ToolsFile};

/// What a menu's row stands for, the plugin dialog asks for and a run runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Plugin(Plugin),
    /// A tool of the tools file, which may change while its dialog is open.
    Tool(ToolId),
}

/// A plugin or a tool to run on an image.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub target: Target,
    pub input: PathBuf,
    /// Its settings, as the dialog gives them: none for a tool that asks
    /// for none.
    pub values: Values,
    pub write_to: WriteTo,
}

impl Launch {
    /// Start it on its image, of which `kind` is what Theia knows. A tool
    /// that has gone from the file does nothing.
    pub fn start(
        &self,
        kind: Kind,
        tools: &ToolsFile,
        temp_folder: &Path,
        remembered: &mut Remembered,
        runs: &mut Runs,
    ) {
        let temp = self.write_to.temp(temp_folder);
        match &self.target {
            Target::Plugin(plugin) => {
                self.save(plugin.command(), remembered);
                self.start_plugin(*plugin, temp, runs);
            }
            Target::Tool(id) => {
                let Some(tool) = tools.get(id) else {
                    return;
                };
                // A tool that asks for nothing had no dialog.
                if tool.asks() {
                    self.save(&remembered::tool_section(&tool.name), remembered);
                }
                let prepared = match tools::prepare(tool, &self.input, &self.values, temp) {
                    Ok(prepared) => prepared,
                    Err(why) => return runs.not_started(&tool.name, &self.input, why),
                };
                if let Some(why) = tool.accepts.refusal(&tool.name, kind) {
                    runs.not_started(&tool.name, &self.input, why);
                } else if tool.accepts.fits(kind) == Some(true) {
                    runs.start(prepared);
                } else {
                    let (accepts, name) = (tool.accepts.clone(), tool.name.clone());
                    let input = self.input.clone();
                    runs.start_checked(prepared, move || check(&accepts, &name, &input));
                }
            }
        }
    }

    /// Save what the dialog chose, for its next time.
    fn save(&self, section: &str, remembered: &mut Remembered) {
        let write_to = (WriteTo::KEY, self.write_to.text());
        remembered.save(section, &self.values, &[write_to]);
    }

    fn start_plugin(&self, plugin: Plugin, temp: Option<&Path>, runs: &mut Runs) {
        let (input, values) = (&self.input, &self.values);
        let destination = Destination::new(plugin.output(input, values), temp, input);
        if destination.over_image(input).is_some() {
            let why = "Its file would be the image itself.".to_owned();
            runs.not_started(plugin.name(), input, why);
            return;
        }
        info!(plugin = plugin.name(), input = %input.display(), output = %destination.output.display(), ?values, "converting");
        let work = plugin.work(input, &destination.output, values);
        runs.start_built_in(plugin.name(), input, destination, work);
    }
}

/// Read the image at `input` to see whether the tool `name` takes it, and
/// if not, why. One Theia can't read isn't handed to a tool that asked for
/// certain images only.
fn check(accepts: &Accepts, name: &str, input: &Path) -> Result<(), String> {
    let read = loader::decode(input).map_err(|why| {
        format!("Theia couldn't read the image to see whether {name} takes it: {why}")
    })?;
    match accepts.refusal(name, Kind::of(input, Some(&read.image), None)) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::runs::{End, Keeping, RunView};
    use crate::tools::NO_VALUES;

    /// What runs start with, and a folder of captures, `Game`, beside the
    /// temporary folder, `temp`.
    struct Scene {
        folder: PathBuf,
        tools: ToolsFile,
        remembered: Remembered,
        runs: Runs,
    }

    impl Scene {
        fn new(name: &str, tools: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("theia launch {name} {}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(folder.join("Game")).unwrap();
            Self {
                folder,
                tools: ToolsFile::parse(tools),
                remembered: Remembered::default(),
                runs: Runs::new(Arc::new(|| {})),
            }
        }

        /// A file of the captures' folder.
        fn game(&self, path: &str) -> PathBuf {
            path.split('/')
                .fold(self.folder.join("Game"), |folder, name| folder.join(name))
        }

        /// The same file in the temporary folder.
        fn temp(&self, path: &str) -> PathBuf {
            path.split('/')
                .fold(self.folder.join("temp").join("Game"), |folder, name| {
                    folder.join(name)
                })
        }

        /// Start `target` on `input`, which Theia hasn't read, and give its
        /// run once it has ended.
        fn run(
            &mut self,
            target: Target,
            input: &Path,
            values: &Values,
            write_to: WriteTo,
        ) -> RunView {
            let launch = Launch {
                target,
                input: input.to_owned(),
                values: values.clone(),
                write_to,
            };
            self.launch(&launch, Kind::of(input, None, None))
        }

        /// The same, where Theia knows the image as `kind`.
        fn launch(&mut self, launch: &Launch, kind: Kind) -> RunView {
            let temp = self.folder.join("temp");
            launch.start(
                kind,
                &self.tools,
                &temp,
                &mut self.remembered,
                &mut self.runs,
            );
            self.wait(|run| run.end.is_some())
        }

        /// The newest run, once it is as `done` asks.
        fn wait(&self, done: impl Fn(&RunView) -> bool) -> RunView {
            let started = Instant::now();
            loop {
                let run = self.runs.views().pop().expect("a run");
                if done(&run) {
                    return run;
                }
                assert!(started.elapsed() < Duration::from_secs(60), "{run:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for Scene {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// A plugin writes next to the image, or into the temporary folder,
    /// from where Keep moves its file to the same place next to the image.
    /// Both save its settings and where it writes.
    #[test]
    fn a_plugin_writes_where_its_dialog_says() {
        let mut scene = Scene::new("plugin", "");
        let input = scene.game("shot.png");
        let chart =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets/hdr-chart-pq.png");
        std::fs::copy(chart, &input).unwrap();
        let target = Target::Plugin(Plugin::SdrJpeg);
        let values = Plugin::SdrJpeg.page().defaults();
        let output = Plugin::SdrJpeg.output(&input, &values);
        let name = output.file_name().unwrap().to_str().unwrap();
        let place = format!("conversions-sdr-jpeg/{name}");
        assert_eq!(output, scene.game(&place));

        let run = scene.run(target.clone(), &input, &values, WriteTo::Temp);
        assert_eq!(run.end, Some(End::Done));
        let trial = scene.temp(&place);
        assert_eq!(run.output.as_deref(), Some(trial.as_path()));
        assert!(trial.is_file() && !output.exists());
        let remembered = |scene: &Scene| {
            let section = Plugin::SdrJpeg.command();
            let write_to = scene.remembered.text(section, WriteTo::KEY);
            let quality = scene.remembered.number(section, "quality");
            (write_to.map(str::to_owned), quality)
        };
        let quality = Some(values["quality"]);
        assert_eq!(remembered(&scene), (Some("temp".to_owned()), quality));

        scene.runs.keep(run.id);
        let kept = scene.wait(|run| run.keep.as_ref().unwrap().state != Keeping::Moving);
        assert_eq!(kept.keep.unwrap().state, Keeping::Kept);
        assert_eq!(kept.output.as_deref(), Some(output.as_path()));
        assert!(output.is_file() && !trial.exists());

        let run = scene.run(target, &input, &values, WriteTo::Next);
        assert_eq!(run.end, Some(End::Done));
        assert_eq!(run.output.as_deref(), Some(output.as_path()));
        assert_eq!(run.keep, None);
        assert_eq!(remembered(&scene), (Some("next".to_owned()), quality));
    }

    /// A plugin whose file would be the image itself, which only a link can
    /// make happen, doesn't start, and the image stays as it is.
    #[test]
    fn a_plugin_never_writes_over_the_image() {
        let mut scene = Scene::new("plugin over image", "");
        let input = scene.game("shot.png");
        std::fs::write(&input, b"image").unwrap();
        let values = Plugin::SdrJpeg.page().defaults();
        let output = Plugin::SdrJpeg.output(&input, &values);
        std::fs::create_dir_all(output.parent().unwrap()).unwrap();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&input, &output);
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&input, &output);
        if let Err(error) = linked {
            // Windows lets only some users make links.
            eprintln!("no link, no test: {error}");
            return;
        }
        // Into the temporary folder too: Keep would move it over the image.
        for write_to in [WriteTo::Next, WriteTo::Temp] {
            let run = scene.run(Target::Plugin(Plugin::SdrJpeg), &input, &values, write_to);
            let why = "Its file would be the image itself.".to_owned();
            assert_eq!(run.end, Some(End::NotStarted(why)));
            assert_eq!(std::fs::read(&input).unwrap(), b"image");
        }
    }

    /// A tool that takes only some images, on one Theia hasn't read: Theia
    /// reads it, and the tool runs or its notice says why not. Nothing is
    /// read where what Theia knows settles it, the format alone does, or the
    /// tool takes the image both as SDR and as HDR.
    #[test]
    fn a_tool_runs_only_on_images_it_takes() {
        let copy = if cfg!(windows) {
            "cmd /c copy ${input} ${output}"
        } else {
            "cp ${input} ${output}"
        };
        let tool = |name: &str, accepts: &str| {
            format!(
                "[[tool]]\nname = \"{name}\"\ncommand = '''{copy}'''\n\
                 output = \"${{input.dir}}/{name}/${{input.name}}\"\n\
                 accepts = {accepts}\n\n"
            )
        };
        let tools = [
            tool("Upscale", r#"["sdr"]"#),
            tool("Shrink", r#"["png"]"#),
            tool("Label", r#"["sdr", "hdr"]"#),
        ]
        .concat();
        let mut scene = Scene::new("accepts", &tools);
        for tool in &scene.tools.tools {
            assert!(tool.can_run(), "{:?}", tool.problem);
        }
        let [upscale, shrink, label] = [0, 1, 2].map(|index| Target::Tool(scene.tools.id(index)));
        let [hdr, sdr, broken] = ["hdr.png", "sdr.png", "broken.png"].map(|name| scene.game(name));
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test_assets");
        std::fs::copy(assets.join("hdr-chart-pq.png"), &hdr).unwrap();
        std::fs::copy(assets.join("basn6a08.png"), &sdr).unwrap();
        std::fs::write(&broken, b"image").unwrap();

        let run = scene.run(upscale.clone(), &sdr, &NO_VALUES, WriteTo::Next);
        assert_eq!(run.end, Some(End::Done), "{run:?}");
        assert!(scene.game("Upscale/sdr.png").is_file());

        let run = scene.run(upscale.clone(), &hdr, &NO_VALUES, WriteTo::Next);
        let refused = "This is an HDR PNG, and Upscale takes only SDR images.";
        assert_eq!(run.end, Some(End::NotStarted(refused.to_owned())));
        assert!(!scene.game("Upscale/hdr.png").exists());

        let run = scene.run(upscale.clone(), &broken, &NO_VALUES, WriteTo::Next);
        let Some(End::NotStarted(why)) = run.end else {
            panic!("{run:?}");
        };
        let unread = "Theia couldn't read the image to see whether Upscale takes it: ";
        assert!(why.starts_with(unread), "{why}");
        // Its format is all the first asks for, and the second takes it as
        // SDR and as HDR, so nobody has to read it.
        for target in [shrink, label] {
            let run = scene.run(target, &broken, &NO_VALUES, WriteTo::Next);
            assert_eq!(run.end, Some(End::Done), "{run:?}");
        }

        // What Theia knows already counts, without reading the image again.
        let launch = Launch {
            target: upscale,
            input: broken.clone(),
            values: NO_VALUES.clone(),
            write_to: WriteTo::Next,
        };
        let known = |hdr| Kind {
            hdr: Some(hdr),
            ..Kind::of(&broken, None, None)
        };
        let run = scene.launch(&launch, known(true));
        assert_eq!(run.end, Some(End::NotStarted(refused.to_owned())));
        let run = scene.launch(&launch, known(false));
        assert_eq!(run.end, Some(End::Done), "{run:?}");
    }

    /// A tool that asks for settings writes where its dialog says, and they
    /// are saved. One that doesn't has nothing to save. One that would
    /// write over the image, or whose file Keep would move there, doesn't
    /// start.
    #[test]
    fn a_tool_writes_where_its_dialog_says() {
        // A copy, in the system's own shell. It takes the setting too, so
        // that isn't added to its end.
        let copy = if cfg!(windows) {
            "cmd /c copy ${input} ${output} && rem ${scale}"
        } else {
            "sh -c 'cp \"$0\" \"$1\"' ${input} ${output} ${scale}"
        };
        let setting = "[[tool.setting]]\nkey = \"scale\"\ndefault = 2\nmin = 1\nmax = 4\n";
        let tools = format!(
            "[[tool]]\nname = \"Upscale\"\ncommand = '''{copy}'''\n\
             output = \"${{input.dir}}/upscaled/${{input.stem}} x${{scale}}.png\"\n{setting}\n\
             [[tool]]\nname = \"Copy\"\ncommand = '''{}'''\n\
             output = \"${{input.dir}}/copies/${{input.name}}\"\n\n\
             [[tool]]\nname = \"Over it\"\ncommand = '''{copy}'''\n\
             output = \"${{input}}\"\n{setting}",
            copy.replace("${scale}", "1")
        );
        let mut scene = Scene::new("tool", &tools);
        for tool in &scene.tools.tools {
            assert!(tool.can_run(), "{:?}", tool.problem);
        }
        let input = scene.game("shot.png");
        std::fs::write(&input, b"image").unwrap();
        let values = Values::from([("scale".to_owned(), 3)]);
        let [upscale, copy, over_it] = [0, 1, 2].map(|index| Target::Tool(scene.tools.id(index)));

        let run = scene.run(upscale, &input, &values, WriteTo::Temp);
        assert_eq!(run.end, Some(End::Done), "{run:?}");
        assert_eq!(run.output, Some(scene.temp("upscaled/shot x3.png")));
        let keep = run.keep.unwrap();
        assert_eq!(keep.files[0].to, scene.game("upscaled/shot x3.png"));
        let section = remembered::tool_section("Upscale");
        assert_eq!(scene.remembered.number(&section, "scale"), Some(3));
        let write_to = scene.remembered.text(&section, WriteTo::KEY);
        assert_eq!(write_to, Some("temp"));

        let run = scene.run(copy, &input, &NO_VALUES, WriteTo::Next);
        assert_eq!(run.end, Some(End::Done), "{run:?}");
        assert_eq!(run.output, Some(scene.game("copies/shot.png")));
        assert_eq!(run.keep, None);
        let section = remembered::tool_section("Copy");
        assert_eq!(scene.remembered.text(&section, WriteTo::KEY), None);

        for write_to in [WriteTo::Next, WriteTo::Temp] {
            let run = scene.run(over_it.clone(), &input, &values, write_to);
            let Some(End::NotStarted(why)) = run.end else {
                panic!("{run:?}");
            };
            assert!(why.starts_with("Its output is the image itself"), "{why}");
            assert_eq!(std::fs::read(&input).unwrap(), b"image");
        }
    }
}
