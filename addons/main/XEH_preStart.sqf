// The Arma server looks for its voice server as soon as it starts, before any mission.
if (isDedicated) then {
    "tfar_voice" callExtension ["init", []];
    "tfar_voice" callExtension ["link:start", [9987, "", ""]];
};
