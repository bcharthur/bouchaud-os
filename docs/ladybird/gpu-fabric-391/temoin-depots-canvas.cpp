// Compte les bitmaps partageables de l'epreuve putImageData dans WebContent.
#include <LibGfx/Bitmap.h>
#include <cstdio>
using Resultat = ErrorOr<NonnullRefPtr<Gfx::Bitmap>>;
Resultat alloue(Gfx::BitmapFormat, Gfx::AlphaType, Gfx::IntSize)
    asm("__real__ZN3Gfx6Bitmap16create_shareableENS_12BitmapFormatENS_9AlphaTypeENS_4SizeIiEE");
Resultat observe(Gfx::BitmapFormat, Gfx::AlphaType, Gfx::IntSize)
    asm("__wrap__ZN3Gfx6Bitmap16create_shareableENS_12BitmapFormatENS_9AlphaTypeENS_4SizeIiEE");
Resultat observe(Gfx::BitmapFormat format, Gfx::AlphaType alpha, Gfx::IntSize taille)
{
    auto sortie = alloue(format, alpha, taille);
    if (!sortie.is_error() && (taille == Gfx::IntSize { 512, 256 } || taille == Gfx::IntSize { 7, 6 }))
        std::fprintf(stderr, "SONDE_DEPOT w=%d h=%d octets=%zu\n", taille.width(), taille.height(), sortie.value()->size_in_bytes());
    return sortie;
}
