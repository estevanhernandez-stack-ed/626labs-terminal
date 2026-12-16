//! The "New report" toast. A click on it opens the report in the report
//! window. Text goes in through the XML DOM, so it stays plain text.
//!
//! The toast keeps its click handler only while the Agent holds the toast
//! object, so the desktop keeps the last [`KEEP`] alive. An older toast in
//! the notification centre does nothing when clicked; Reports still lists
//! the report.

use std::collections::VecDeque;
use std::sync::Mutex;

use windows::core::{h, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// Report toasts kept able to open their report (as many as reports kept).
pub const KEEP: usize = crate::report::KEEP;

/// The toast XML: title and body as text nodes, the default scenario (it
/// leaves the screen on its own), and a body launch argument.
pub fn template(title: &str, body: &str) -> windows::core::Result<XmlDocument> {
    let doc = XmlDocument::new()?;
    let toast = doc.CreateElement(h!("toast"))?;
    toast.SetAttribute(h!("launch"), h!("report"))?;
    let visual = doc.CreateElement(h!("visual"))?;
    let binding = doc.CreateElement(h!("binding"))?;
    binding.SetAttribute(h!("template"), h!("ToastGeneric"))?;
    for line in [title, body] {
        let text = doc.CreateElement(h!("text"))?;
        text.SetInnerText(&HSTRING::from(line))?;
        binding.AppendChild(&text)?;
    }
    visual.AppendChild(&binding)?;
    toast.AppendChild(&visual)?;
    doc.AppendChild(&toast)?;
    Ok(doc)
}

/// A toast with no click action: title and body as text nodes. The XML DOM
/// keeps both as plain text.
pub fn plain_template(title: &str, body: &str) -> windows::core::Result<XmlDocument> {
    let doc = XmlDocument::new()?;
    let toast = doc.CreateElement(h!("toast"))?;
    let visual = doc.CreateElement(h!("visual"))?;
    let binding = doc.CreateElement(h!("binding"))?;
    binding.SetAttribute(h!("template"), h!("ToastGeneric"))?;
    for line in [title, body] {
        let text = doc.CreateElement(h!("text"))?;
        text.SetInnerText(&HSTRING::from(line))?;
        binding.AppendChild(&text)?;
    }
    visual.AppendChild(&binding)?;
    toast.AppendChild(&visual)?;
    doc.AppendChild(&toast)?;
    Ok(doc)
}

/// Shows a plain-text toast with nothing to click: the "Ran <label> under
/// your approval" notice for a timed run (`timed::run_toast_text`).
pub fn show_plain(app_id: &str, title: &str, body: &str) -> windows::core::Result<()> {
    let toast = ToastNotification::CreateToastNotification(&plain_template(title, body)?)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?.Show(&toast)
}

/// The live report toasts, oldest first.
#[derive(Default)]
pub struct ReportToasts(Mutex<VecDeque<ToastNotification>>);

impl ReportToasts {
    /// Shows the toast. `on_click` runs on a Windows thread when it is clicked.
    pub fn show<F>(
        &self,
        app_id: &str,
        title: &str,
        body: &str,
        on_click: F,
    ) -> windows::core::Result<()>
    where
        F: Fn() + Send + 'static,
    {
        self.show_tagged(app_id, title, body, None, on_click)
    }

    /// [`Self::show`] with a tag: a newer toast with the same tag replaces
    /// the older one in the notification centre.
    pub fn show_tagged<F>(
        &self,
        app_id: &str,
        title: &str,
        body: &str,
        tag: Option<&str>,
        on_click: F,
    ) -> windows::core::Result<()>
    where
        F: Fn() + Send + 'static,
    {
        let toast = ToastNotification::CreateToastNotification(&template(title, body)?)?;
        if let Some(tag) = tag {
            toast.SetTag(&HSTRING::from(tag))?;
            toast.SetGroup(h!("session-reports"))?;
        }
        toast.Activated(&TypedEventHandler::new(
            move |_, _: windows::core::Ref<windows::core::IInspectable>| {
                on_click();
                Ok(())
            },
        ))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?
            .Show(&toast)?;
        let mut live = self.0.lock().unwrap();
        live.push_back(toast);
        while live.len() > KEEP {
            live.pop_front();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timed_run_toast_is_plain_text_with_no_click_action() {
        let text = crate::timed::run_toast_text("Build <b>&</b>", 6);
        let doc = plain_template("Timed approval", &text).unwrap();
        let xml = doc.GetXml().unwrap().to_string();
        assert!(
            xml.contains("Build &lt;b&gt;&amp;&lt;/b&gt; under your approval"),
            "{xml}"
        );
        assert!(!xml.contains("<b>") && !xml.contains("launch"), "{xml}");
    }

    #[test]
    fn markup_in_a_report_title_stays_plain_text() {
        let doc = template("New report: <b>x</b> & y", "From Duet (connected app).").unwrap();
        let xml = doc.GetXml().unwrap().to_string();
        assert!(xml.contains("&lt;b&gt;x&lt;/b&gt; &amp; y"), "{xml}");
        assert!(!xml.contains("<b>"), "{xml}");
        assert!(xml.contains("launch=\"report\""), "{xml}");
        assert!(!xml.contains("scenario"), "{xml}");
    }
}
