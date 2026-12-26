# Sends notifications of our own (as PowerShell), to have some to look at.
param([int]$N = 3)
[void][Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]; [void][Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime]
$to=[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe')
1..$N | % { $x=New-Object Windows.Data.Xml.Dom.XmlDocument; $x.LoadXml("<toast><visual><binding template='ToastGeneric'><text>Meniscus test $_</text><text>A second line that is rather long, to see how it ends at the edge</text></binding></visual><audio silent='true'/></toast>"); $to.Show((New-Object Windows.UI.Notifications.ToastNotification $x)); Start-Sleep -m 60 }
