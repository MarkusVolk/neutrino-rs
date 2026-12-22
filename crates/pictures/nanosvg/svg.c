/* nanosvg (zlib licence, Mikko Mononen) for one picture at a time */
#include <float.h>
#include <math.h>
#include <stdio.h>
#include <string.h>
#define NANOSVG_ALL_COLOR_KEYWORDS
#define NANOSVG_IMPLEMENTATION
#include "nanosvg.h"
#define NANOSVGRAST_IMPLEMENTATION
#include "nanosvgrast.h"

/* text is written to; it ends with a zero */
void *nn_svg_open(char *text, float *w, float *h)
{
	NSVGimage *image = nsvgParse(text, "px", 96.0f);
	if (image) {
		*w = image->width;
		*h = image->height;
	}
	return image;
}

/* RGBA, w * h * 4 bytes */
int nn_svg_draw(void *image, float scale, unsigned char *to, int w, int h)
{
	NSVGrasterizer *rast = nsvgCreateRasterizer();
	if (!rast)
		return 0;
	nsvgRasterize(rast, image, 0, 0, scale, to, w, h, w * 4);
	nsvgDeleteRasterizer(rast);
	return 1;
}

void nn_svg_close(void *image)
{
	nsvgDelete(image);
}
