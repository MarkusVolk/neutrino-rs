//! Serves a directory over HTTP and HTTPS on 127.0.0.1, to try browsers and other clients with it.
//! cargo run -p nn-web --example files -- DIRECTORY CERTIFICATES

use nn_web::cert::{Certificates, Names};
use nn_web::http::{Files, Handler, Limits, Request, Response, Server, Url, listen};
use std::error::Error;
use std::sync::Arc;

struct Pages(Files);

impl Handler for Pages {
    fn body_limit(&self, _: &Request) -> usize {
        0
    }

    fn answer(&self, request: Request) -> Response {
        self.0.answer(&Url::new(&request.uri), &request.headers).unwrap_or_else(|| Response::new(404))
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(own), Some(certificates)) = (args.next(), args.next()) else {
        return Err("DIRECTORY CERTIFICATES".into());
    };
    let types = Files::parse_types("html:text/html,css:text/css,js:text/javascript,txt:text/plain,ts:video/MP2T");
    let pages = Arc::new(Pages(Files { own: own.into(), types, ..Files::default() }));
    let now = std::time::UNIX_EPOCH.elapsed()?.as_secs() as i64;
    let names = Names { host: "localhost".into(), addresses: Vec::new() };
    let pair = Certificates::new(certificates).server(&names, now)?;
    let tls = nn_web::tls::server_config(&pair.key, &pair.chain)?;
    let start = |tls| {
        let listener = listen(Some([127, 0, 0, 1].into()), 0)?;
        Server::start(listener, pages.clone(), tls, Limits::default())
    };
    let (http, https) = (start(None)?, start(Some(tls))?);
    println!("http://{} https://{}", http.address()?, https.address()?);
    std::io::stdin().read_line(&mut String::new())?;
    Ok(())
}
