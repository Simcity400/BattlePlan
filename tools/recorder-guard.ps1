function Get-GameBlockingRecorder {
    Get-CimInstance Win32_Process -Filter "Name = 'battleplan-cli.exe' OR Name = 'battleplan.exe' OR Name = 'battleplan-recorder.exe'" | Where-Object {
        $tool = [regex]::Match([string]$_.CommandLine, '^\s*(?:"[^"]+"|[^\s"]+)\s+(?:"dev"|dev)\s+(?:"([^"\s]+)"|([^"\s]+))(?:\s|$)')
        $tool = $tool.Groups[1].Value + $tool.Groups[2].Value
        if ($_.Name -ieq 'battleplan-recorder.exe') { $tool -cne 'clock' } else { $tool -ceq 'record' }
    }
}
