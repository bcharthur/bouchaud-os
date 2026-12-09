// Exécuté dans WebContent par la fixture de qualification GPU Fabric.
(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 64;
    canvas.height = 32;
    const ctx = canvas.getContext("2d");
    const pixel = (data, x, y) =>
        Array.from(data.data.slice((y * data.width + x) * 4, (y * data.width + x) * 4 + 4)).join(",");
    function check(data, x, y, expected) {
        const actual = pixel(data, x, y);
        if (actual !== expected)
            throw Error("pixel " + x + "," + y + " obtenu=" + actual + " attendu=" + expected);
    }
    try {
        ctx.fillStyle = "red";
        ctx.fillRect(0, 0, 64, 32);
        let previous = ctx.getImageData(4, 5, 8, 8);
        const start = performance.now();
        for (let i = 0; i < 48; ++i) {
            previous.data.fill(0);
            previous = ctx.getImageData(4, 5, 8, 8);
            check(previous, 7, 7, "255,0,0,255");
        }
        const elapsed = performance.now() - start;
        ctx.fillStyle = "lime";
        ctx.fillRect(4, 5, 1, 1);
        let changed = ctx.getImageData(4, 5, 8, 8);
        check(changed, 0, 0, "0,255,0,255");
        check(changed, 7, 7, "255,0,0,255");
        check(previous, 0, 0, "255,0,0,255");
        check(ctx.getImageData(0, 0, 8, 8), 0, 0, "255,0,0,255");
        const copy = document.createElement("canvas").getContext("2d");
        copy.drawImage(canvas, 0, 0);
        ctx.clearRect(0, 0, 64, 32);
        check(copy.getImageData(4, 5, 8, 8), 0, 0, "0,255,0,255");
        check(ctx.getImageData(4, 5, 8, 8), 0, 0, "0,0,0,0");
        canvas.width = 64;
        check(ctx.getImageData(4, 5, 8, 8), 7, 7, "0,0,0,0");
        console.log("CANVAS_TRANSFERTS_OK lectures=48 ms=" + elapsed);
        ctx.fillStyle = "blue";
        ctx.fillRect(0, 0, 64, 32);
        const corner = ctx.getImageData(-1, -2, 3, 4);
        check(corner, 0, 0, "0,0,0,0");
        check(corner, 0, 3, "0,0,0,0");
        check(corner, 1, 2, "0,0,255,255");
        const bottom = ctx.getImageData(65, 34, -3, -4);
        check(bottom, 0, 0, "0,0,255,255");
        check(bottom, 2, 3, "0,0,0,0");
        check(ctx.getImageData(-2147483648, 0, -1, 1), 0, 0, "0,0,0,0");
        check(ctx.getImageData(0, 2147483647, 1, 1), 0, 0, "0,0,0,0");
        console.log("CANVAS_BORDS_OK");
    } catch (error) {
        console.log("CANVAS_TRANSFERTS_ECHEC " + error.message);
    }
})();

(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 17;
    canvas.height = 19;
    const ctx = canvas.getContext("2d");
    const image = ctx.createImageData(512, 256);
    const offset = (250 * image.width + 505) * 4;
    image.data[offset + 3] = 255;
    try {
        ctx.fillStyle = "blue";
        ctx.fillRect(0, 0, 17, 19);
        const start = performance.now();
        for (let i = 1; i <= 24; ++i) {
            image.data[offset] = i;
            ctx.putImageData(image, -505, -250);
        }
        // Mutation après enregistrement, avant la lecture qui vide le flux.
        image.data[offset] = 255;
        ctx.putImageData(image, 400, 200);
        const result = ctx.getImageData(0, 0, 17, 19);
        const elapsed = performance.now() - start;
        const pixel = (x, y) => Array.from(result.data.slice((y * 17 + x) * 4, (y * 17 + x) * 4 + 4)).join(",");
        if (pixel(0, 0) !== "24,0,0,255" || pixel(6, 5) !== "0,0,0,0"
            || pixel(7, 5) !== "0,0,255,255" || pixel(0, 6) !== "0,0,255,255")
            throw Error("depot partiel ou pixel exterieur incorrect");
        // Une largeur sale negative est normalisee avant le decoupage.
        ctx.putImageData(image, -505, -250, 512, 256, -7, -6);
        if (ctx.getImageData(0, 0, 1, 1).data[0] !== 255)
            throw Error("rectangle sale negatif");
        canvas.width = 18;
        if (ctx.getImageData(0, 0, 1, 1).data[3] !== 0)
            throw Error("ancienne lecture apres redimensionnement");
        console.log("CANVAS_DEPOTS_OK partiels=24 hors_cadre=1 ms=" + elapsed);
    } catch (error) {
        console.log("CANVAS_TRANSFERTS_ECHEC " + error.message);
    }
})();
