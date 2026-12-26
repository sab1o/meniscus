# Remove only the entries belonging to this installation, even when the EXE is missing.
function Remove-MeniscusDialogRegistration([string]$Library, [string]$Root = 'Software\Classes\CLSID') {
    $user = [Microsoft.Win32.Registry]::CurrentUser
    foreach ($id in '{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}','{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}') {
        $path = "$Root\$id\InProcServer32"
        $key = $user.OpenSubKey($path)
        if (!$key) { continue }
        try {
            if ($key.GetValue('') -ne $Library) { continue }
        } finally { $key.Dispose() }
        $key = $user.OpenSubKey($path, $true)
        if (!$key) { continue }
        try {
            if ($key.GetValue('') -ne $Library) { continue }
            $key.DeleteValue('', $false)
            $key.DeleteValue('ThreadingModel', $false)
            $empty = !$key.ValueCount -and !$key.SubKeyCount
        } finally { $key.Dispose() }
        if ($empty) { $user.DeleteSubKey($path, $false) }
    }
}
