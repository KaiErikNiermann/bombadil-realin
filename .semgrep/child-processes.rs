use tokio::process::Command;

async fn chained() {
    // ruleid: realin-spawn-without-kill-on-drop
    let _child = Command::new("Xvfb").arg(":9").spawn();
    // ok: realin-spawn-without-kill-on-drop
    let _child = Command::new("Xvfb").kill_on_drop(true).arg(":9").spawn();
}

async fn built_in_steps() {
    let mut cmd = Command::new("bombadil");
    cmd.arg("test");
    // ruleid: realin-spawn-without-kill-on-drop
    let _child = cmd.stdout(std::process::Stdio::piped()).spawn();
}

async fn set_before() {
    let mut cmd = Command::new("bombadil");
    cmd.kill_on_drop(true);
    // ok: realin-spawn-without-kill-on-drop
    let _child = cmd.spawn();
}

async fn chained_on_a_variable() {
    let mut cmd = Command::new("bombadil");
    // ok: realin-spawn-without-kill-on-drop
    let _child = cmd.stdout(std::process::Stdio::piped()).kill_on_drop(true).spawn();
}

fn std_command_has_no_kill_on_drop() {
    // ok: realin-spawn-without-kill-on-drop
    let _child = std::process::Command::new("true").arg("x").spawn();
}

#[cfg(test)]
mod tests {
    async fn test_code_is_left_alone() {
        // ok: realin-spawn-without-kill-on-drop
        let _child = tokio::process::Command::new("true").spawn();
    }
}
