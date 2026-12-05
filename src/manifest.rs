use anyhow::{Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// A lightweight, parsed view of an AndroidManifest.xml.
/// We deliberately keep the raw XML text around too, since writing a
/// fully general AXML/manifest serializer is out of scope for v1 -
/// merges operate on the raw text with targeted insertions instead of
/// a full round-trip object model.
#[derive(Debug, Default, Clone)]
pub struct ManifestInfo {
    pub package: String,
    pub permissions: BTreeSet<String>,
    pub activities: BTreeSet<String>,
    pub services: BTreeSet<String>,
    pub receivers: BTreeSet<String>,
    pub min_sdk: Option<String>,
    pub target_sdk: Option<String>,
    pub raw_xml: String,
}

pub fn parse(manifest_path: &Path) -> Result<ManifestInfo> {
    let raw = fs::read_to_string(manifest_path)
        .with_context(|| format!("Reading {}", manifest_path.display()))?;

    let mut reader = Reader::from_str(&raw);
    reader.trim_text(true);

    let mut info = ManifestInfo {
        raw_xml: raw.clone(),
        ..Default::default()
    };

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                for attr in e.attributes().flatten() {
                    let key = String::from_utf8_lossy(attr.key.as_ref()).to_string();
                    let val = attr.unescape_value().unwrap_or_default().to_string();

                    match name.as_str() {
                        "manifest" if key.ends_with("package") => info.package = val.clone(),
                        "uses-permission" if key.ends_with("name") => {
                            info.permissions.insert(val.clone());
                        }
                        "activity" if key.ends_with("name") => {
                            info.activities.insert(val.clone());
                        }
                        "service" if key.ends_with("name") => {
                            info.services.insert(val.clone());
                        }
                        "receiver" if key.ends_with("name") => {
                            info.receivers.insert(val.clone());
                        }
                        "uses-sdk" if key.ends_with("minSdkVersion") => {
                            info.min_sdk = Some(val.clone())
                        }
                        "uses-sdk" if key.ends_with("targetSdkVersion") => {
                            info.target_sdk = Some(val.clone())
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(anyhow::anyhow!(
                    "XML parse error at position {}: {:?}",
                    reader.buffer_position(),
                    e
                ))
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(info)
}

/// Merge N manifests into one, unioning permissions/components under the
/// chosen primary package name. This is a text-level merge: it starts
/// from the primary manifest's raw XML and inserts any <uses-permission>,
/// <activity>, <service>, <receiver> tags from the others that aren't
/// already present, right before </application> or </manifest>.
pub fn merge_manifests(primary: &ManifestInfo, others: &[ManifestInfo]) -> Result<String> {
    let mut xml = primary.raw_xml.clone();

    let mut extra_perm_tags = String::new();
    let mut extra_component_tags = String::new();

    for other in others {
        for perm in &other.permissions {
            if !primary.permissions.contains(perm) {
                extra_perm_tags.push_str(&format!(
                    "    <uses-permission android:name=\"{}\" />\n",
                    perm
                ));
            }
        }
        // Activities/services/receivers from merged apps are renamed during
        // the smali merge step (see merge.rs) before this runs, so by the
        // time we get here `other.activities` etc. already reflect the
        // post-rename, collision-free class names.
        for activity in &other.activities {
            if !primary.activities.contains(activity) {
                extra_component_tags.push_str(&format!(
                    "        <activity android:name=\"{}\" android:exported=\"false\" />\n",
                    activity
                ));
            }
        }
        for service in &other.services {
            if !primary.services.contains(service) {
                extra_component_tags.push_str(&format!(
                    "        <service android:name=\"{}\" android:exported=\"false\" />\n",
                    service
                ));
            }
        }
        for receiver in &other.receivers {
            if !primary.receivers.contains(receiver) {
                extra_component_tags.push_str(&format!(
                    "        <receiver android:name=\"{}\" android:exported=\"false\" />\n",
                    receiver
                ));
            }
        }
    }

    if !extra_perm_tags.is_empty() {
        if let Some(pos) = xml.find("<application") {
            xml.insert_str(pos, &extra_perm_tags);
        } else {
            anyhow::bail!("Could not find <application> tag to insert merged permissions");
        }
    }

    if !extra_component_tags.is_empty() {
        if let Some(pos) = xml.rfind("</application>") {
            xml.insert_str(pos, &extra_component_tags);
        } else {
            anyhow::bail!("Could not find </application> tag to insert merged components");
        }
    }

    Ok(xml)
}

/// Diff two manifests' permission sets - used by verify.rs to flag
/// anything that appeared in the output that wasn't in any input.
pub fn permission_diff<'a>(
    before: &'a ManifestInfo,
    after: &'a ManifestInfo,
) -> (Vec<&'a String>, Vec<&'a String>) {
    let added: Vec<&String> = after.permissions.difference(&before.permissions).collect();
    let removed: Vec<&String> = before.permissions.difference(&after.permissions).collect();
    (added, removed)
}
