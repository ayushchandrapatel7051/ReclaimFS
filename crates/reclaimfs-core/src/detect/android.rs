//! Recognises the parts of the Android SDK and its virtual devices.

use super::finding::{Ecosystem, Group, Installed, Recognised, Restoration, is_plain_word};
use super::view::DirView;
use super::{Clue, Detector};

pub(super) const DETECTORS: &[&dyn Detector] = &[&SdkPart, &VirtualDevice];

/// One part of the SDK in one version. The SDK as a whole is never a finding.
struct SdkPart;

/// What a part is, by where it lies.
struct Part {
    title: &'static str,
    /// What `sdkmanager` calls it.
    package: Vec<String>,
    installed: Option<Installed>,
}

impl Detector for SdkPart {
    fn id(&self) -> &'static str {
        "android-sdk-part"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("source.properties"), Clue::Holds("package.xml")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let part = part(directory)?;
        // Other tools use both file names, ROS for example `package.xml`.
        let mark = if directory
            .read_text("source.properties")
            .is_some_and(|text| text.lines().any(|line| line.starts_with("Pkg.")))
        {
            "source.properties"
        } else if directory
            .read_text("package.xml")
            .is_some_and(|text| text.contains("localPackage"))
        {
            "package.xml"
        } else {
            return None;
        };
        let mut found = Recognised::new(part.title, Group::Toolchain, Ecosystem::Android);
        found.evidence = vec![format!(
            "It holds {mark}, which the Android SDK manager writes."
        )];
        found.restoration.downloads = true;
        if part.package.iter().all(|name| is_plain_word(name)) {
            let package = part.package.join(";");
            found.cleanup = Some(format!("sdkmanager --uninstall \"{package}\""));
            found.restoration = Restoration {
                command: Some(format!("sdkmanager \"{package}\"")),
                downloads: true,
            };
        }
        found.installed = part.installed.into_iter().collect();
        Some(found)
    }
}

fn part(directory: DirView<'_>) -> Option<Part> {
    let name = directory.name();
    let parent = directory.parent()?;
    if name == "emulator" {
        return Some(Part {
            title: "Android Emulator",
            package: vec![name.into()],
            installed: None,
        });
    }
    let installed = |tool, version: &str| {
        Some(Installed {
            name: tool,
            version: version.into(),
        })
    };
    let (title, installed) = match parent.name() {
        "platforms" => (
            "Android platform",
            installed(
                "Android platform",
                name.strip_prefix("android-").unwrap_or(name),
            ),
        ),
        "build-tools" => (
            "Android build tools",
            installed("Android build tools", name),
        ),
        "ndk" => ("Android NDK", installed("Android NDK", name)),
        "sources" => ("Android sources", None),
        "cmake" => ("Android CMake", None),
        _ => {
            // `system-images/<platform>/<variant>/<processor>`.
            let platform = parent.parent()?;
            let category = platform.parent()?;
            if category.name() != "system-images" {
                return None;
            }
            return Some(Part {
                title: "Android system image",
                package: [category, platform, parent, directory]
                    .map(|step| step.name().into())
                    .into(),
                installed: None,
            });
        }
    };
    Some(Part {
        title,
        package: vec![parent.name().into(), name.into()],
        installed,
    })
}

/// A virtual device of the Android emulator.
struct VirtualDevice;

impl Detector for VirtualDevice {
    fn id(&self) -> &'static str {
        "android-emulator"
    }

    fn clues(&self) -> &'static [Clue] {
        &[Clue::Holds("config.ini")]
    }

    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised> {
        let name = directory.name().strip_suffix(".avd")?;
        let config = directory.read_text("config.ini")?;
        let is_device = config.lines().any(|line| {
            ["hw.", "image.sysdir.", "AvdId", "avd."]
                .iter()
                .any(|key| line.starts_with(key))
        });
        if !is_device {
            return None;
        }
        let mut found = Recognised::new(
            "Android virtual device",
            Group::DeviceData,
            Ecosystem::Android,
        );
        found.evidence = vec!["It holds config.ini with the settings of a virtual device.".into()];
        found.review = vec![
            "It holds the apps and data of the virtual device, which exist nowhere else.".into(),
        ];
        if is_plain_word(name) {
            found.cleanup = Some(format!("avdmanager delete avd --name {name}"));
        }
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;

    const PROPERTIES: &str = "Pkg.Revision=34.0.0\n";

    #[test]
    fn each_part_of_the_sdk_is_recognised_by_itself() {
        let parts = [
            ("platforms/android-34", "platforms;android-34"),
            ("build-tools/34.0.0", "build-tools;34.0.0"),
            ("ndk/26.1.10909125", "ndk;26.1.10909125"),
            ("sources/android-34", "sources;android-34"),
            ("cmake/3.22.1", "cmake;3.22.1"),
            (
                "system-images/android-34/google_apis/x86_64",
                "system-images;android-34;google_apis;x86_64",
            ),
            ("emulator", "emulator"),
        ];
        let sample = Sample::new(&[]);
        for (path, _) in parts {
            sample.add(&format!("Sdk/{path}/source.properties"), PROPERTIES);
        }
        let found = sample.recognise(DETECTORS);
        assert_eq!(found.len(), parts.len(), "{found:?}");
        for (path, package) in parts {
            let part = &found[&format!("Sdk/{path}")];
            assert_eq!(part.group, Group::Toolchain);
            assert_eq!(
                part.cleanup,
                Some(format!("sdkmanager --uninstall \"{package}\""))
            );
        }
        assert_eq!(found["Sdk/platforms/android-34"].installed[0].version, "34");
        let ndk = &found["Sdk/ndk/26.1.10909125"];
        assert_eq!(ndk.installed[0].version, "26.1.10909125");
    }

    #[test]
    fn a_package_file_of_another_tool_is_left_alone() {
        let sample = Sample::new(&[
            ("robot/platforms/arm/package.xml", "<package format=\"3\"/>"),
            ("web-app/platforms/web/source.properties", "name=web\n"),
            // Written by the SDK manager, but not where it puts parts.
            ("downloads/tool/source.properties", PROPERTIES),
            (
                "Sdk/platforms/android-34/package.xml",
                "<ns2:localPackage/>",
            ),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            ["Sdk/platforms/android-34"]
        );
    }

    #[test]
    fn a_virtual_device_needs_a_look() {
        let sample = Sample::new(&[
            ("avd/Phone_34.avd/config.ini", "hw.ramSize=2048\n"),
            ("avd/My Phone.avd/config.ini", "AvdId=x\n"),
            ("avd/notes.avd/config.ini", "title=notes\n"),
            ("tool/config.ini", "hw.ramSize=1\n"),
        ]);
        let found = sample.recognise(DETECTORS);
        assert_eq!(found.len(), 2, "{found:?}");
        let phone = &found["avd/Phone_34.avd"];
        assert_eq!(phone.group, Group::DeviceData);
        assert_eq!(phone.review.len(), 1);
        assert_eq!(
            phone.cleanup.as_deref(),
            Some("avdmanager delete avd --name Phone_34")
        );
        // The name would need quotes.
        assert_eq!(found["avd/My Phone.avd"].cleanup, None);
    }
}
