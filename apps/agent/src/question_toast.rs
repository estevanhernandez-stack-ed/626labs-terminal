//! Question toasts with answer buttons, built directly on WinRT so each one
//! carries a tag. The tag lets the Agent take a question's toast off the
//! screen and out of the notification centre once the question has ended
//! (answered or timed out), and lets a new run clear the last run's.
//!
//! Why: a Reminder toast stays on screen until it is dismissed. Without
//! this, a toast from an ended question (or an ended process) stays up, and
//! a click on its buttons reaches nothing.

use std::sync::atomic::{AtomicU64, Ordering};

use windows::core::{h, Interface, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastDismissalReason, ToastNotification, ToastNotificationManager,
};

/// Every question toast is in this group; plain notifications are not.
pub const QUESTION_GROUP: &str = "questions";

static NEXT_TAG: AtomicU64 = AtomicU64::new(1);

/// A question toast on screen. Dropping it does not remove it: call
/// [`QuestionToast::remove`] when the question ends.
pub struct QuestionToast {
    app_id: String,
    tag: String,
    toast: ToastNotification,
}

/// The launch argument of a click on the toast body (not on a button).
pub const BODY_ARGUMENT: &str = "body";

/// What the person did with the toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastEvent {
    /// Clicked the button with this index.
    Button(usize),
    /// Clicked the toast body. Windows closes the toast, so the question
    /// has to go somewhere else to be answered.
    Body,
    /// Closed the toast.
    Closed,
}

/// The toast XML: title and question as text nodes (so markup stays plain
/// text), the Reminder scenario, and one button per option whose argument
/// is its index, never its text. With no options (a free-text question)
/// it has no buttons and the default scenario: it only points at the
/// window, where the text box is.
pub fn template(
    title: &str,
    question: &str,
    options: &[String],
) -> windows::core::Result<XmlDocument> {
    let doc = XmlDocument::new()?;
    let toast = doc.CreateElement(h!("toast"))?;
    if !options.is_empty() {
        toast.SetAttribute(h!("scenario"), h!("reminder"))?;
    }
    toast.SetAttribute(h!("launch"), &HSTRING::from(BODY_ARGUMENT))?;
    let visual = doc.CreateElement(h!("visual"))?;
    let binding = doc.CreateElement(h!("binding"))?;
    binding.SetAttribute(h!("template"), h!("ToastGeneric"))?;
    for line in [title, question] {
        let text = doc.CreateElement(h!("text"))?;
        text.SetInnerText(&HSTRING::from(line))?;
        binding.AppendChild(&text)?;
    }
    visual.AppendChild(&binding)?;
    toast.AppendChild(&visual)?;
    let audio = doc.CreateElement(h!("audio"))?;
    audio.SetAttribute(h!("silent"), h!("true"))?;
    toast.AppendChild(&audio)?;
    if !options.is_empty() {
        let actions = doc.CreateElement(h!("actions"))?;
        for (i, option) in options.iter().enumerate() {
            let action = doc.CreateElement(h!("action"))?;
            action.SetAttribute(h!("content"), &HSTRING::from(option.as_str()))?;
            action.SetAttribute(h!("arguments"), &HSTRING::from(format!("option{i}")))?;
            actions.AppendChild(&action)?;
        }
        toast.AppendChild(&actions)?;
    }
    doc.AppendChild(&toast)?;
    Ok(doc)
}

/// The button index in a toast argument (`option2` gives 2).
pub fn parse_answer(argument: &str) -> Option<usize> {
    argument.strip_prefix("option")?.parse().ok()
}

/// What an activation argument means: a button, the body (its launch
/// argument, or none), or nothing we sent.
pub fn parse_activation(argument: &str) -> Option<ToastEvent> {
    if argument.is_empty() || argument == BODY_ARGUMENT {
        return Some(ToastEvent::Body);
    }
    parse_answer(argument).map(ToastEvent::Button)
}

impl QuestionToast {
    /// Shows the question. `on_event` hears each button click, body click
    /// and close, on a Windows thread.
    pub fn show<F>(
        app_id: &str,
        title: &str,
        question: &str,
        options: &[String],
        on_event: F,
    ) -> windows::core::Result<Self>
    where
        F: Fn(ToastEvent) + Clone + Send + 'static,
    {
        let toast =
            ToastNotification::CreateToastNotification(&template(title, question, options)?)?;
        let tag = format!("q{}", NEXT_TAG.fetch_add(1, Ordering::Relaxed));
        toast.SetTag(&HSTRING::from(tag.as_str()))?;
        toast.SetGroup(&HSTRING::from(QUESTION_GROUP))?;

        let closed = on_event.clone();
        toast.Activated(&TypedEventHandler::new(
            move |_, args: windows::core::Ref<windows::core::IInspectable>| {
                let event = args
                    .as_ref()
                    .and_then(|a| a.cast::<ToastActivatedEventArgs>().ok())
                    .and_then(|a| a.Arguments().ok())
                    .and_then(|s| parse_activation(&s.to_string()));
                if let Some(e) = event {
                    on_event(e);
                }
                Ok(())
            },
        ))?;
        toast.Dismissed(
            &TypedEventHandler::new(
                move |_,
                      args: windows::core::Ref<
                    windows::UI::Notifications::ToastDismissedEventArgs,
                >| {
                    let user = args
                        .as_ref()
                        .and_then(|a| a.Reason().ok())
                        .is_some_and(|r| r == ToastDismissalReason::UserCanceled);
                    if user {
                        closed(ToastEvent::Closed);
                    }
                    Ok(())
                },
            ),
        )?;

        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?
            .Show(&toast)?;
        Ok(Self {
            app_id: app_id.to_owned(),
            tag,
            toast,
        })
    }

    /// Takes the toast off the screen and out of the notification centre.
    /// Missing is fine (the person may have closed it).
    pub fn remove(&self) {
        let app = HSTRING::from(self.app_id.as_str());
        if let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(&app) {
            let _ = notifier.Hide(&self.toast);
        }
        if let Ok(history) = ToastNotificationManager::History() {
            let _ = history.RemoveGroupedTagWithId(
                &HSTRING::from(self.tag.as_str()),
                &HSTRING::from(QUESTION_GROUP),
                &app,
            );
        }
    }
}

/// Removes every question toast this app left in the notification centre,
/// from this run or an earlier one. Plain notifications stay.
pub fn clear_questions(app_id: &str) {
    if let Ok(history) = ToastNotificationManager::History() {
        let _ = history.RemoveGroupWithId(&HSTRING::from(QUESTION_GROUP), &HSTRING::from(app_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_in_the_question_stays_plain_text() {
        let doc = template(
            "Question from X (agent key)",
            "<b>bold</b> [link](https://x.y) & more",
            &["Yes".into(), "<No>".into()],
        )
        .unwrap();
        let xml = doc.GetXml().unwrap().to_string();
        assert!(xml.contains("&lt;b&gt;bold&lt;/b&gt;"), "{xml}");
        assert!(!xml.contains("<b>"), "{xml}");
        assert!(xml.contains("content=\"&lt;No&gt;\""), "{xml}");
        assert!(xml.contains("arguments=\"option1\""), "{xml}");
        assert!(xml.contains("scenario=\"reminder\""), "{xml}");
        assert!(xml.contains("launch=\"body\""), "{xml}");
    }

    #[test]
    fn a_free_text_question_toast_has_no_buttons_and_plain_text() {
        let doc = template("Question from X (agent key)", "<i>Why?</i> & how", &[]).unwrap();
        let xml = doc.GetXml().unwrap().to_string();
        assert!(xml.contains("&lt;i&gt;Why?&lt;/i&gt; &amp; how"), "{xml}");
        assert!(!xml.contains("<action"), "{xml}");
        assert!(!xml.contains("scenario"), "{xml}");
        assert!(xml.contains("launch=\"body\""), "{xml}");
        assert!(xml.contains("silent=\"true\""), "{xml}");
    }

    #[test]
    fn button_arguments_carry_the_index_only() {
        assert_eq!(parse_answer("option0"), Some(0));
        assert_eq!(parse_answer("option4"), Some(4));
        assert_eq!(parse_answer("Yes"), None);
        assert_eq!(parse_answer("option"), None);
        assert_eq!(parse_answer("optionx"), None);
    }

    #[test]
    fn a_body_click_is_told_apart_from_a_button() {
        assert_eq!(parse_activation("body"), Some(ToastEvent::Body));
        assert_eq!(parse_activation(""), Some(ToastEvent::Body));
        assert_eq!(parse_activation("option2"), Some(ToastEvent::Button(2)));
        assert_eq!(parse_activation("Yes"), None);
    }
}
