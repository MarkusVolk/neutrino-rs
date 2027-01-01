/* La7: its player leaves Widevine to Encrypted Media Extensions, which the
 * browser lacks. The films come from an address of their own; before one the
 * player fetches a ticket, and with it Neutrino asks for the license. */
(function () {
	if (location.host != 'ht.la7.it')
		return;

	var FILMS = 'https://d3iki3eydrtvsa.cloudfront.net/';
	var LICENSE = 'https://svc-01.la7play.it/appPlayer/widevine.php?header-nvpreauth=';

	window.__neutrinoPage = {
		command: function (line, post) {
			var ticket = window.atk && window.atk.preAuthToken;
			if (ticket && line.indexOf('play ' + FILMS) == 0)
				post('drm ' + LICENSE + encodeURIComponent(ticket));
			return false;
		}
	};

	/* the live stream is to play only once it is loaded, but Neutrino loads what it plays */
	var load = HTMLMediaElement.prototype.load;
	HTMLMediaElement.prototype.load = function () {
		load.call(this);
		if (/\/Live\.mpd(\?|$)/.test(this.src) && this.paused)
			this.play();
	};

	/* an entry of Neutrino leads to the media library, which waits for the up
	 * key behind the programme of the channel; a question about consent is first */
	if (location.hash != '#la7play')
		return;
	var tries = 120;
	var opening = setInterval(function () {
		var consent = window.cmpManager;
		if (consent && consent.isCMPVisible && consent.isCMPVisible())
			return;
		if (!tries--)
			clearInterval(opening);
		document.dispatchEvent(new Event('VK_UP'));
	}, 500);
	document.addEventListener('APP_START', function () { clearInterval(opening); });
})();
