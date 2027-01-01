Set fso = CreateObject("Scripting.FileSystemObject")
Set shell = CreateObject("WScript.Shell")
dir = fso.GetParentFolderName(WScript.ScriptFullName)
cmd = "pyw """ & dir & "\web_app.py"" --auto-exit"
shell.Run cmd, 0, False
