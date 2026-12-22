use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use app_agent::request::{Asked, parse};
use serde_json::{Value, json};

const ANSWERS_WITHIN: Duration = Duration::from_secs(300);

type Waiting = Arc<Mutex<HashMap<u64, Sender<Value>>>>;

pub struct Served {
    child: Child,
    input: Mutex<Option<ChildStdin>>,
    waiting: Waiting,
    asked: AtomicU64,
}

impl Served {
    pub fn start(mut command: Command) -> Self {
        let mut child = command.arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("the command server starts");
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let waiting = Waiting::default();
        let answered = Arc::clone(&waiting);
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let Ok(message) = serde_json::from_str::<Value>(&line) else { break };
                let asker = message["id"].as_u64().and_then(|id| answered.lock().unwrap_or_else(PoisonError::into_inner).remove(&id));
                if let Some(asker) = asker {
                    let _ = asker.send(message);
                }
            }
            answered.lock().unwrap_or_else(PoisonError::into_inner).clear();
        });
        Served { child, input: Mutex::new(Some(input)), waiting, asked: AtomicU64::new(0) }
    }

    pub fn ask<S: AsRef<str>>(&self, args: &[S]) -> Value {
        let words: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        let request = match parse(words.iter().map(Into::into), &std::env::current_dir().unwrap()) {
            Ok(Asked::Run(request)) => request,
            Ok(_) => panic!("{words:?} is not a command that runs"),
            Err((_, why)) => panic!("{words:?} is not a command: {}", why.message),
        };
        let id = self.asked.fetch_add(1, Ordering::Relaxed);
        let (sender, answer) = channel();
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner).insert(id, sender);
        let params = crate::agent_contract::carried(&json!({ "name": request.command.tool(), "arguments": request.args }));
        let call = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params });
        writeln!(self.input.lock().unwrap_or_else(PoisonError::into_inner).as_mut().unwrap(), "{call}").expect("the command server takes a command");
        let reply = answer.recv_timeout(ANSWERS_WITHIN).unwrap_or_else(|why| panic!("the command server did not answer {words:?}: {why}"));
        let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{words:?} was answered without an envelope: {reply}"));
        serde_json::from_str(text).unwrap_or_else(|why| panic!("{words:?} was not answered with one JSON envelope: {why}\n{text}"))
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        drop(self.input.lock().unwrap_or_else(PoisonError::into_inner).take());
        if std::thread::panicking() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        } else {
            let status = self.child.wait().expect("the command server ends");
            assert!(status.success(), "the command server ended with {status}");
        }
    }
}
