# Runs a build or test command gently on a PC someone is using: below-normal priority (inherited by every child
# process), cargo limited to 4 jobs, under guarded-run's memory and time limits.
#
# pwsh -NoProfile -File tools/build-low.ps1 <command> [args...]
#   e.g. pwsh -NoProfile -File tools/build-low.ps1 cargo test --release -p pill
# Limits: env BUILD_MEM_MB (default 12000) and BUILD_TIME_SEC (default 1500).
# No param block: every argument, -p included, goes to the command.
$mem = if ($env:BUILD_MEM_MB) { $env:BUILD_MEM_MB } else { '12000' }
$time = if ($env:BUILD_TIME_SEC) { $env:BUILD_TIME_SEC } else { '1500' }
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$env:CARGO_BUILD_JOBS = '4'
& pwsh -NoProfile -File "$HOME/.claude/tools/sandbox-run/guarded-run.ps1" -MemMB $mem -TimeSec $time -- @args
exit $LASTEXITCODE
