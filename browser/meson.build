# the HbbTV browser, a program of its own that Neutrino starts on red
project('neutrino-hbbtv', 'c', meson_version : '>=1.0', default_options : ['c_std=gnu11', 'warning_level=1'])

own_dir = get_option('prefix') / get_option('libdir') / 'neutrino-hbbtv'
data_dir = get_option('prefix') / get_option('datadir') / 'neutrino-hbbtv'
backend = 'WPEBackend-neutrino'

glib = dependency('glib-2.0')
wpe = dependency('wpe-1.0')

# the browser renders into GBM buffers and hands them to Neutrino
shared_library(backend, 'backend.c',
	dependencies : [glib, wpe, dependency('egl'), dependency('gbm')],
	c_args : '-DEGL_NO_X11=1',
	gnu_symbol_visibility : 'hidden',
	install : true,
	install_dir : own_dir)

executable('neutrino-hbbtv', 'browser.c',
	dependencies : [glib, wpe, dependency('wpe-webkit-2.0'), dependency('xkbcommon')],
	c_args : [
		'-DBACKEND_LIBRARY="' + own_dir / 'lib' + backend + '.so"',
		'-DHBBTV_SCRIPT="' + data_dir / 'hbbtv.js"',
		'-DHBBTV_SITES="' + data_dir / 'sites"',
	],
	install : true)

install_data('hbbtv.js', install_dir : data_dir)
install_subdir('sites', install_dir : data_dir)
