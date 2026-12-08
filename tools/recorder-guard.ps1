function Get-GameBlockingRecorder {
    Get-CimInstance Win32_Process -Filter "Name = 'battleplan-recorder-cli.exe' OR Name = 'recorder.exe' OR Name = 'battleplan-recorder.exe'" | Where-Object {
        $_.Name -ieq 'battleplan-recorder.exe' -or $_.CommandLine -cnotmatch '^\s*(?:"[^"]+"|[^\s"]+)\s+(?:"(?:answers|inspect|clock)"|answers|inspect|clock)(?:\s|$)'
    }
}
