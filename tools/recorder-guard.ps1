function Get-GameBlockingRecorder {
    Get-CimInstance Win32_Process -Filter "Name = 'battleplan-cli.exe' OR Name = 'battleplan.exe' OR Name = 'battleplan-recorder.exe'" | Where-Object {
        $_.Name -ieq 'battleplan-recorder.exe' -or $_.CommandLine -cmatch '^\s*(?:"[^"]+"|[^\s"]+)\s+(?:"dev"|dev)\s+(?:"record"|record)(?:\s|$)'
    }
}
