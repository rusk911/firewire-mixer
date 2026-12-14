# Usage examples

## One DICE audio interface, 5 musicians, direct stereo In Ear Monitoring for quiet rehearsals.

You can use one Focusrite Saffire PRO 40 interface for independent stereo IEM monitoring buses, controllable from mobile phone or tablet browsers over LAN/WiFi. 

Assuming you have dedicated drum mixer or electronic drums with stereo output. Drums input is stereo, so you can use just overhead mics or stereo drum source in this scenario.

Connect your interface to firewire port. Set up system sound server. If you use Pipewire, set your device to Pro Audio profile in system sound settings and set 48000 Hz sample rate and 256 samples buffer size. It should work fine on any old hardware. If you want to use Jack server instead, then unload and blacklist ALSA's snd_dice kernel module and disable pipewire's Jack emulation, it should be enough. Pipewire will handle system sounds via builtin realtek and your Saffire PRO 40 will work exclusively with Jack and FFADO driver. Ensure you have libffado2 and jack2-firewire packages installed. Select "firewire" driver in qJackctl and set 48000 Hz samplerate and 256 samples buffer / 3 periods. Then start Jack server.

Open FireMix app. Click on tray icon and choose your Focusrite Saffire PRO 40. A mixer window will open. Switch to Router tab and set it as follows:

![FireMix usage 1 Router](img/usage_1_router.png)

Then switch to Monitor tab, disable "Hardware control" button on right panel and put all faders to max.

![FireMix usage 1 Monitor](img/usage_1_monitor.png)

Then switch to Settings tab and choose Mixer subsection. Push "Hide unused" button.

![FireMix usage 1 Settings Mixer](img/usage_1_settings_mixer.png)

Now you can switch to Mixer tab. You will see 10 tabs - per each output. Click Stereo button in master section and first tab will be combined with the next tab. Then switch to next mono tab and do same until you see 5 tabs above faders which are now 5 stereo buses. Now you can label your buses by doubleclick on tabs. Then choose what input channels will be stereo by clicking on stereo button on a channel stripe. It will be combined with next stripe to a stereo channel. Now you can label input channels by typing in text fields below channel faders. Now repeat same layout for all remaining tabs.

![FireMix usage 1 Mixer](img/usage_1_mixer.png)

If you have a wifi router, connect PC to the router and all your cell phones to same router's WiFi. Then click on tray icon, choose Settings and enable websockets server on System tab. Now you can open Settings -> Web tab on mixer window, choose a bus you want to open on mobile phone and point phone's camera to QR code below. Phone camera app should recognize the QR code and show a button to open URL in your phone's browser. Alternatively you can use one of your phones hot spot.

![FireMix usage 1 Settings Web](img/usage_1_settings_web.png)

Mixer app is set up for rehearsal!

Saffire PRO 40 have 2 stereo headphone amplifiers, connected in parallel to line outputs 7, 8, 9, and 10. It can be used for wired phones for Drummer and keyboardist, others can connect their stereo wireless transmitters or wired personal stereo headphone amplifiers to outputs 1 through 6.

Click to PFM button and adjust your input gain on a device so the peak meter hit 0 db but not above.
Best practice is to start your personal mix from all faders around -12 db. Use personal headphone amp hardware volume as master volume. Monitor your peak meters to not go above 0 db, or you will hear clipped signal.

Open your DAW with backing track and point master bus to Jack ports 1 and 2 and your click track to Jack port 3. All daws do it in different way, so read your DAW documentation.

Connect all your Jack input ports to DAW tracks and you can record all inputs separately while your monitor mixes will work directly on hardware without any latency.

If you have shared rehearsal room and want to share hardware with other bands, you can save mixer preset per band on Settings -> Preset tab, then reload it on next rehearsal.