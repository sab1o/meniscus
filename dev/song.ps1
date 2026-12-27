# For dev/native.ps1: a song that is nobody's, with a name and a cover, played without a sound, so that the control center has
# something to show. It ends by itself, and at once if another program has music on: what the user listens to is not shown.
param([string]$Folder="$PSScriptRoot\..\target\dev\native")
$ErrorActionPreference='Stop'; Add-Type -AssemblyName System.Runtime.WindowsRuntime
$as=[WindowsRuntimeSystemExtensions].GetMethods() | ? { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | select -First 1
function Wait-For($what,$type){ $t=$as.MakeGenericMethod($type).Invoke($null,@($what)); $t.Wait(); $t.Result }
[void][Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager,Windows.Media.Control,ContentType=WindowsRuntime]
[void][Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime]; [void][Windows.Storage.Streams.RandomAccessStreamReference,Windows.Storage.Streams,ContentType=WindowsRuntime]
[void][Windows.Media.Core.MediaSource,Windows.Media.Core,ContentType=WindowsRuntime]; [void][Windows.Media.Playback.MediaPlayer,Windows.Media.Playback,ContentType=WindowsRuntime]
$all=Wait-For ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])
if($null -ne $all.GetCurrentSession()){ exit 1 }
$Folder=(Resolve-Path $Folder).Path
$sound=Wait-For ([Windows.Storage.StorageFile]::GetFileFromPathAsync("$Folder\song.mp4")) ([Windows.Storage.StorageFile])
$cover=Wait-For ([Windows.Storage.StorageFile]::GetFileFromPathAsync("$Folder\cover.jpg")) ([Windows.Storage.StorageFile])
$item=[Windows.Media.Playback.MediaPlaybackItem]::new([Windows.Media.Core.MediaSource]::CreateFromStorageFile($sound))
$is=$item.GetDisplayProperties(); $is.Type=[Windows.Media.MediaPlaybackType]::Music
$is.MusicProperties.Title='First Light'; $is.MusicProperties.Artist='The Weekend Project'; $is.Thumbnail=[Windows.Storage.Streams.RandomAccessStreamReference]::CreateFromFile($cover)
$item.ApplyDisplayProperties($is)
$player=[Windows.Media.Playback.MediaPlayer]::new(); $player.IsMuted=$true; $player.Volume=0; $player.Source=$item; $player.PlaybackSession.Position=[TimeSpan]::FromSeconds(71); $player.Play()
Start-Sleep 600
