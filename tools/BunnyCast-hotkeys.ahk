; BunnyCast global hotkeys (AutoHotkey v2: https://www.autohotkey.com)
; Works while the game window has focus. It only listens for YOUR key presses and
; sends a message to BunnyCast on this PC. It never sends keys or clicks to the game.
;
;   F9  = Gates open! (start the loaded race from 0)
;   F10 = nudge -0.1s (overlay is ahead of the game)
;   F11 = nudge +0.1s (overlay is behind the game)
;   F8  = pause / play
;
; Change the keys below if they clash with something you use.
#Requires AutoHotkey v2.0
#SingleInstance Force

Bunny(body) {
    try {
        req := ComObject("WinHttp.WinHttpRequest.5.1")
        req.Open("POST", "http://127.0.0.1:5310/api/replay", false)
        req.SetRequestHeader("Content-Type", "application/json")
        req.Send(body)
    } catch {
        TrayTip("BunnyCast isn't running", "BunnyCast")
    }
}

F9:: Bunny('{"action":"go"}')
F10:: Bunny('{"action":"nudge","value":-0.1}')
F11:: Bunny('{"action":"nudge","value":0.1}')
F8:: Bunny('{"action":"toggle"}')
