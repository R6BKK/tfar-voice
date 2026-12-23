/*
    TFAR Voice. Players talk with a program outside the game (TFAR Voice.exe). It takes
    TeamSpeak's place at TFAR's own bridge, so TFAR runs unchanged and players' games load no
    other extension. Only the Arma server loads ours, which connects it to the voice server.
*/

tfar_voice_fnc_notify = {
    params ["_text"];
    if (hasInterface) then {systemChat format ["TFAR Voice: %1", _text]};
    diag_log format ["[TFAR Voice] %1", _text];
};

// ---- players: words for the program, over TFAR's bridge
tfar_voice_fnc_ask = {"task_force_radio_pipe" callExtension ((["TFV"] + _this) joinString toString [9])};
tfar_voice_fnc_tell = {"task_force_radio_pipe" callExtension (((["TFV"] + _this) joinString toString [9]) + "~")};

tfar_voice_fnc_join = {
    ["join", getPlayerUID player, getText (configFile >> "CfgPatches" >> "tfar_voice_main" >> "version")] call tfar_voice_fnc_tell;
};

// Every other second: what the program has to say, and whether it needs a pass.
tfar_voice_fnc_poll = {
    private _answer = ["poll"] call tfar_voice_fnc_ask;
    if ((_answer select [0, 1]) != "[") exitWith {
        if (!tfar_voice_missing && {diag_tickTime > tfar_voice_since + 5}) then {
            tfar_voice_missing = true;
            ["the program isn't running, so you have no voice. Start ""TFAR Voice.exe"" from the mod's folder"] call tfar_voice_fnc_notify;
        };
    };
    if (tfar_voice_missing) then {
        tfar_voice_missing = false;
        ["the program is running"] call tfar_voice_fnc_notify;
    };
    (parseSimpleArray _answer) params ["", "_joined", "_needsPass", "_briefing", "_texts"];
    tfar_voice_splitBy = _briefing;
    {[_x] call tfar_voice_fnc_notify} forEach _texts;
    // The program was started again in the middle of a mission.
    if (!_joined) exitWith {call tfar_voice_fnc_join};
    if (!_needsPass) exitWith {tfar_voice_tries = 0};
    if (diag_tickTime > tfar_voice_nextPass) then {
        tfar_voice_nextPass = diag_tickTime + 5;
        tfar_voice_tries = tfar_voice_tries + 1;
        if (tfar_voice_tries == 5) then {
            ["the Arma server doesn't reach a voice server. Tell the admin"] call tfar_voice_fnc_notify;
        };
        ["tfar_voice_requestPass", [getPlayerUID player, clientOwner]] call CBA_fnc_serverEvent;
    };
};

if (hasInterface) then {
    tfar_voice_splitBy = "side";
    tfar_voice_missing = false;
    tfar_voice_since = diag_tickTime;
    tfar_voice_nextPass = 0;
    tfar_voice_tries = 0;
    // TFAR's own hint would send players to TeamSpeak. Ours says what to do.
    ["CBA_settingsInitialized", {tfar_core_noTSNotConnectedHint = true}] call CBA_fnc_addEventHandler;

    ["tfar_voice_pass", {(["pass"] + _this) call tfar_voice_fnc_tell}] call CBA_fnc_addEventHandler;
    ["tfar_voice_refused", {(["refused"] + _this) call tfar_voice_fnc_tell}] call CBA_fnc_addEventHandler;

    // The program has keys of its own. These are for sticks and pedals.
    [
        "TFAR Voice", "tfar_voice_ptt", ["Direct speech (push-to-talk)", "Hold to talk to people nearby. The program TFAR Voice has a key for this too, which also works outside the game."],
        {["talk", "1"] call tfar_voice_fnc_tell; false},
        {["talk", "0"] call tfar_voice_fnc_tell; false},
        [0, [false, false, false]]
    ] call CBA_fnc_addKeybind;
    [
        "TFAR Voice", "tfar_voice_mute", ["Microphone off and on", "The program TFAR Voice has a key for this too, which also works outside the game."],
        {["mute"] call tfar_voice_fnc_tell; true},
        {false},
        [0, [false, false, false]]
    ] call CBA_fnc_addKeybind;
};

// ---- the Arma server
[
    "tfar_voice_port", "EDITBOX",
    ["UDP port", "Which voice server to use, if there are several on the server's computer. Otherwise it is found by itself."],
    ["TFAR Voice", "Server"], "9987", 1, {}, true
] call CBA_fnc_addSetting;
[
    "tfar_voice_address", "EDITBOX",
    ["Public server address", "IP or host name players reach the voice server at. Only needed if the voice server doesn't find its public IP by itself, and it isn't set on its admin panel."],
    ["TFAR Voice", "Server"], "", 1, {}, true
] call CBA_fnc_addSetting;

if (!isServer || {!isMultiplayer}) exitWith {};

tfar_voice_fnc_ext = {
    params ["_function", ["_args", []]];
    ("tfar_voice" callExtension [_function, _args]) params [["_result", ""], ["_code", -1]];
    if (_code != 0) then {
        diag_log format ["[TFAR Voice] %1 failed: %2 (%3)", _function, _result, _code];
    };
    _result
};

// Steam ID -> whose computer
tfar_voice_owners = createHashMap;
["tfar_voice_requestPass", {
    params ["_uid", "_owner"];
    private _user = (allUsers apply {getUserInfo _x}) select {(_x select 1) == _owner};
    if (_user isEqualTo [] || {((_user select 0) select 2) != _uid}) exitWith {
        diag_log format ["[TFAR Voice] %1 asked for a pass with the wrong Steam ID %2", _owner, _uid];
    };
    tfar_voice_owners set [_uid, _owner];
    ["link:pass", [_uid]] call tfar_voice_fnc_ext;
}] call CBA_fnc_addEventHandler;

addMissionEventHandler ["ExtensionCallback", {
    params ["_name", "_function", "_data"];
    if (_name != "tfar_voice") exitWith {};
    private _args = parseSimpleArray _data;
    switch (_function) do {
        case "link": {diag_log format ["[TFAR Voice] %1", _args select 0]};
        case "pass": {
            _args params ["_uid", "_pass", "_address", "_fingerprint"];
            private _owner = tfar_voice_owners getOrDefault [_uid, -1];
            if (_owner > 0) then {["tfar_voice_pass", [_uid, _address, _fingerprint, _pass], _owner] call CBA_fnc_ownerEvent};
        };
        case "refused": {
            _args params ["_uid", "_reason"];
            private _owner = tfar_voice_owners getOrDefault [_uid, -1];
            if (_owner > 0) then {["tfar_voice_refused", [_reason], _owner] call CBA_fnc_ownerEvent};
        };
        case "deadhear": {
            {
                [_x, _args select 0, 2, "server", true] call CBA_settings_fnc_set;
            } forEach ["TFAR_spectatorCanHearFriendlies", "TFAR_spectatorCanHearEnemyUnits"];
        };
    };
}];

// For the admin panel: the mission and who plays.
tfar_voice_fnc_report = {
    private _args = [
        missionName,
        time == 0,
        (missionNamespace getVariable ["TFAR_spectatorCanHearFriendlies", true]) || {missionNamespace getVariable ["TFAR_spectatorCanHearEnemyUnits", true]}
    ];
    {
        private _info = getUserInfo _x;
        if (_info isNotEqualTo [] && {!(_info select 7)}) then {
            private _unit = _info param [10, objNull];
            private _state = [["dead", "alive"] select (alive _unit), "lobby"] select (isNull _unit);
            _args append [_info select 2, _info select 3, str side group _unit, groupId group _unit, _state];
        };
    } forEach allUsers;
    ["link:state", _args] call tfar_voice_fnc_ext;
};
