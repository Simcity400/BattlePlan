use crate::saving;
use crate::session::{self, Done, Drafts, Ending};
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_QUIT};

type Answer = Box<dyn FnOnce(Drafts) + Send>;

struct Heard {
    done: Done,
    saving: Mutex<Option<&'static str>>,
    answers: Mutex<Vec<Option<Answer>>>,
}

impl Ending for Heard {
    fn commit(&self) {
        println!("ends");
    }
    fn done(&self) -> &Done {
        &self.done
    }
    fn saving(&self) -> Option<&'static str> {
        *self.saving.lock().unwrap()
    }
    fn check_drafts(&self, answer: Answer) {
        let mut answers = self.answers.lock().unwrap();
        answers.push(Some(answer));
        println!("drafts {}", answers.len());
    }
    fn retire_drafts(&self) {
        println!("retired");
    }
}

fn kept(text: &str) -> Option<&'static str> {
    if text.is_empty() { None } else { Some(Box::leak(text.to_owned().into_boxed_str())) }
}

fn orders(mut heard: impl FnMut(&str, &str) + Send + 'static, ended: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let line = line.unwrap();
            let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
            heard(word, rest);
            println!("did {line}");
        }
        ended();
    });
}

pub fn session(title: &str) {
    let heard = Arc::new(Heard { done: Done::new().unwrap(), saving: Mutex::new(None), answers: Mutex::new(Vec::new()) });
    println!("window {}", session::watch(Arc::clone(&heard) as Arc<dyn Ending>, title).unwrap());
    let thread = unsafe { GetCurrentThreadId() };
    orders(
        move |word, rest| match word {
            "saving" => *heard.saving.lock().unwrap() = kept(rest),
            "answer" => {
                let (number, drafts) = rest.split_once(' ').unwrap();
                let answer = heard.answers.lock().unwrap()[number.parse::<usize>().unwrap() - 1].take();
                answer.unwrap()(match drafts {
                    "clean" => Drafts::Clean,
                    "unsaved" => Drafts::Unsaved,
                    _ => Drafts::Unknown,
                });
            }
            "asks" => println!("awaited {} set {}", heard.done.awaited(), heard.done.is_set()),
            _ => heard.done.set(),
        },
        move || {
            unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) };
        },
    );
    let mut message = MSG::default();
    while unsafe { GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
    println!("closed");
}

pub fn saving(how: &str, title: &str, texts: &[String]) {
    let empty = Arc::new((Mutex::new(false), Condvar::new()));
    let held = Arc::new(Mutex::new(kept(if how == "wait" { "Saving the layout." } else { "" })));
    let hurry = Arc::new(AtomicBool::new(false));
    let (told, reason, fast) = (Arc::clone(&empty), Arc::clone(&held), Arc::clone(&hurry));
    orders(
        move |word, rest| match word {
            "held" => *reason.lock().unwrap() = kept(rest),
            "hurry" => fast.store(true, Ordering::Release),
            _ => {
                *told.0.lock().unwrap() = true;
                told.1.notify_all();
            }
        },
        || {},
    );
    let within = |limit| *empty.1.wait_timeout_while(empty.0.lock().unwrap(), limit, |empty| !*empty).unwrap().0;
    if how == "slow" {
        let work = || {
            while !within(std::time::Duration::from_secs(60)) {}
            7
        };
        println!("ended {}", saving::shown_if_slow(title, &texts[0], work));
    } else {
        saving::wait_until_empty(title, texts, &within, &|| *held.lock().unwrap(), &|| hurry.load(Ordering::Acquire));
        println!("ended");
    }
}
