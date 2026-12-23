if (!isMultiplayer) exitWith {};

if (isServer) then {
    ["init"] call tfar_voice_fnc_ext;
    private _setting = {missionNamespace getVariable [_this select 0, _this select 1]};
    ["link:start", [parseNumber (["tfar_voice_port", "9987"] call _setting), ["tfar_voice_address", ""] call _setting, serverName]] call tfar_voice_fnc_ext;
    [{call tfar_voice_fnc_report}, 2] call CBA_fnc_addPerFrameHandler;
};

if (!hasInterface) exitWith {};

// Its hint would send players to TeamSpeak. Ours says what to do.
TFAR_core_noTSNotConnectedHint = true;

[{!isNull player && {getPlayerUID player != ""}}, {
    call tfar_voice_fnc_join;
    [{call tfar_voice_fnc_poll}, 2] call CBA_fnc_addPerFrameHandler;
}] call CBA_fnc_waitUntilAndExecute;

// Until TFAR takes over (same condition as TFAR's own start): my name, and the players I may
// hear. In parts, because TFAR's bridge only takes 2000 letters at a time.
[{
    if (time > 0 && {!isNull findDisplay 46}) exitWith {
        [_this select 1] call CBA_fnc_removePerFrameHandler;
    };
    if (isNull group player || {tfar_voice_splitBy == "channel"}) exitWith {};
    private _fnc_key = {[side group _this, group _this] select (tfar_voice_splitBy == "squad")};
    private _key = player call _fnc_key;
    private _uids = (allPlayers select {(_x call _fnc_key) isEqualTo _key}) apply {getPlayerUID _x};
    private _last = (ceil (count _uids / 90) max 1) - 1;
    for "_i" from 0 to _last do {
        private _part = _uids select [_i * 90, 90];
        ["briefing", name player, ["0", "1"] select (_i == 0), ["0", "1"] select (_i == _last), _part joinString ","] call tfar_voice_fnc_tell;
    };
}, 1] call CBA_fnc_addPerFrameHandler;

// The dead only talk with the dead: TFAR's spectator voice from the moment of death. TFAR ends it on respawn.
[{
    if (!isNull findDisplay 46 && {!isNull player} && {!alive player} && {!(player getVariable ["TFAR_forceSpectator", false])}) then {
        [player, true] call TFAR_fnc_forceSpectator;
    };
}, 0.1] call CBA_fnc_addPerFrameHandler;
