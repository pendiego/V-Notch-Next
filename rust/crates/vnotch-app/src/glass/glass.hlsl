// Liquid Glass notch: refraction lens over a pre-blurred backdrop, composited with the
// glass body, tint gradient and the rim optics of the C# GlassTintOverlay/host stack.
// Ported from Shaders/LiquidGlassRefraction.hlsl (the non-prefiltered GPU path with the
// optical rim enabled and no animation bleed). Shader model 4_0 for D3D11 feature level 10+.

cbuffer GlassParams : register(b0)
{
    float srcW;
    float srcH;
    float notchW;
    float notchH;
    float offX;
    float offY;
    float bottomCornerR;
    float topCornerR;
    float powerFactor;
    float u_a;
    float u_b;
    float u_c;
    float u_d;
    float u_fPower;
    float u_noise;
    float u_glowWeight;
    float u_glowBias;
    float u_glowEdge0;
    float blurRadius;
    float u_chroma;
    float satFactor;
    float brightAdd;
    float pointerX;
    float pointerY;
    float pointerActive;
    float pressAmount;
    float highlightStrength;
    float flexStrength;
    float lightX;
    float lightY;
    float edgeBend;
    float bevelMode;
    float rimCap;
    float skinMix;
    float hostOpacity;
    float tintOpacity;
    float pad0;
    float pad1;
    float pad2;
    float pad3;
    float pad4;
    float pad5;
    float pad6;
    float pad7;
    float pad8;
    float pad9;
    float pad10;
    float pad11;
};

cbuffer BlurParams : register(b1)
{
    float2 srcTexel;
    float2 dstInv;
    float kawaseOffset;
    float kawaseBlend;
    float2 blurPad;
};

Texture2D backdrop : register(t0);
Texture2D detailTex : register(t1);
SamplerState linearClamp : register(s0);

static const float M_E = 2.718281828459045;

float2 safeNormalize(float2 v)
{
    float lenSq = dot(v, v);
    if (lenSq < 0.000001)
        return float2(0.0, -1.0);
    return v * rsqrt(lenSq);
}

float luminance(float3 col)
{
    return dot(col, float3(0.299, 0.587, 0.114));
}

float smoother01(float x)
{
    x = saturate(x);
    return x * x * x * (x * (x * 6.0 - 15.0) + 10.0);
}

float rand(float2 co)
{
    return frac(sin(dot(co, float2(12.9898, 78.233))) * 43758.5453);
}

float directionalGlow(float2 p)
{
    float lenSq = dot(p, p);
    if (lenSq < 0.000001) return 0.0;
    return (p.y * 0.87758256 - p.x * 0.47942554) * rsqrt(lenSq);
}

// Inside distance (pixels), and the inward normal of the squircle notch outline.
float3 notchDistanceField(float2 localPos, float2 halfSize, float topRadius, float bottomRadius, float nPower)
{
    float px = abs(localPos.x);
    float py = localPos.y;

    float maxRadius = min(halfSize.x, halfSize.y);
    topRadius = clamp(topRadius, 0.0, maxRadius);
    bottomRadius = clamp(bottomRadius, 0.0, maxRadius);

    float r = py < 0.0 ? topRadius : bottomRadius;
    float qx = px - (halfSize.x - r);
    float qy = (py < 0.0 ? -py : py) - (halfSize.y - r);

    float sdf = 0.0;
    float2 d = float2(0.0, 0.0);

    if (qx > 0.0 && qy > 0.0)
    {
        if (abs(nPower - 2.0) < 0.01)
        {
            float lenN = sqrt(qx * qx + qy * qy);
            sdf = lenN - r;
            d = float2(qx, qy * (py < 0.0 ? -1.0 : 1.0));
        }
        else if (abs(nPower - 3.0) < 0.01)
        {
            float qx_3 = qx * qx * qx;
            float qy_3 = qy * qy * qy;
            float lenN = pow(max(qx_3 + qy_3, 0.0001), 0.33333333);
            sdf = lenN - r;
            d = float2(qx * qx, qy * qy * (py < 0.0 ? -1.0 : 1.0));
        }
        else
        {
            float qx_n = pow(max(qx, 0.0001), nPower);
            float qy_n = pow(max(qy, 0.0001), nPower);
            float lenN = pow(qx_n + qy_n, 1.0 / nPower);
            sdf = lenN - r;
            d = float2(pow(max(qx, 0.0001), nPower - 1.0), pow(max(qy, 0.0001), nPower - 1.0) * (py < 0.0 ? -1.0 : 1.0));
        }
    }
    else if (qx > 0.0)
    {
        return float3(r - qx, localPos.x < 0.0 ? 1.0 : -1.0, 0.0);
    }
    else if (qy > 0.0)
    {
        return float3(r - qy, 0.0, py < 0.0 ? 1.0 : -1.0);
    }
    else
    {
        float dX = qx - r;
        float dY = qy - r;
        sdf = max(dX, dY);
        float e = exp(-abs(dX - dY) * 0.35);
        float2 w = dX >= dY ? float2(1.0, e) : float2(e, 1.0);
        d = float2(w.x, w.y * (py < 0.0 ? -1.0 : 1.0));
    }

    float2 pSign = float2(localPos.x < 0.0 ? -1.0 : 1.0, 1.0);
    float2 outwardNormal = float2(0.0, 0.0);
    float dLenSq = dot(d, d);
    if (dLenSq > 0.00001)
    {
        outwardNormal = d * rsqrt(dLenSq) * pSign;
    }

    return float3(-sdf, -outwardNormal.x, -outwardNormal.y);
}

float3 sampleSource(float2 sourcePixel, float2 rcpSourceSize)
{
    float2 uv = saturate(sourcePixel * rcpSourceSize);
    return backdrop.Sample(linearClamp, uv).rgb;
}

// Samples the refracted backdrop along `axis`, with the blue ray split out by `chroma`.
float3 sampleTransmission(float2 pixel, float2 axis, float spread, float chroma, float2 rcpSize)
{
    bool filtered = spread > 0.125;
    float outerOffset = filtered ? spread : 0.0;
    float innerOffset = filtered ? spread : chroma;
    float3 col = sampleSource(pixel - axis * outerOffset, rcpSize);
    if (innerOffset > 0.01)
    {
        float3 inner = sampleSource(pixel + axis * innerOffset, rcpSize);
        float3 weight = float3(-0.45, 0.0, 1.0);
        if (filtered) weight = 0.5 + 0.5 * weight * saturate(chroma / innerOffset);
        col += (inner - col) * weight;
    }
    return saturate(col);
}

float3 finishGlass(float3 col, float2 pixel)
{
    float grainStrength = saturate(u_noise);
    if (grainStrength > 0.001)
        col += (rand(floor(pixel)) - 0.5) * (grainStrength * 0.24);
    float lum = luminance(col);
    return saturate(lum + (col - lum) * max(satFactor, 0.0) + brightAdd);
}

// Premultiplied lens colour for one window pixel; alpha is the silhouette coverage.
float4 shadeGlass(float2 rasterPixel, float2 rcpSourceSize)
{
    float2 notchSize = float2(notchW, notchH);
    float npx = rasterPixel.x - offX;
    float npy = rasterPixel.y - offY;

    float2 localPos = float2(npx - notchW * 0.5, npy - notchH * 0.5);
    float2 halfSize = notchSize * 0.5;

    if (abs(localPos.x) > halfSize.x + 1.5 || abs(localPos.y) > halfSize.y + 1.5)
    {
        return float4(0.0, 0.0, 0.0, 0.0);
    }

    float2 basePixel = float2(npx + offX, npy + offY);

    float nSquircle = max(powerFactor, 1.05);
    float bevelAmt = saturate(bevelMode);
    float paramA = max(u_a, 0.0);
    float paramB = max(u_b, 0.0);
    float paramC = max(u_c, 0.1);
    float paramD = max(u_d, 0.1) * lerp(1.0, 0.58, bevelAmt);
    float fPow = max(u_fPower, 0.1);
    float bend = max(edgeBend, 0.0);

    // The notch hangs from the screen edge: its top is not a glass edge, so the field
    // is pushed above the window and no lens runs along it.
    float2 fieldPos = localPos;
    float2 fieldHalf = halfSize;
    if (rimCap > 0.0 && topCornerR < 0.5)
    {
        float lift = rimCap * 4.0 + 2.0;
        fieldPos.y += lift * 0.5;
        fieldHalf.y += lift * 0.5;
    }
    float notchRadius = min(halfSize.x, halfSize.y);
    float rimRadius = min(notchRadius, rimCap > 0.0 ? rimCap : 24.0);
    float invRim = 1.0 / max(rimRadius, 1.0);
    float logBase = log2(paramC * M_E);
    float edgeLoss = paramB * exp2(-paramA * logBase);
    float decay = paramD * logBase;
    float dome = lerp(0.16, 0.36, bevelAmt) * saturate(paramB * 0.45);
    float lever = rimRadius * 1.5 * bend;

    float invLightRim = 1.0 / max(bottomCornerR * 0.85, lerp(18.0, 28.0, bevelAmt));
    float specStrength = clamp(u_glowWeight, 0.0, 2.5);
    float reflectScale = clamp(u_glowBias, 0.0, 2.5) * 0.72 + specStrength * 0.42;
    float reflectPeak = sqrt(reflectScale);
    float glintScale = 0.14 + 0.35 * specStrength;
    float chamferWidth = lerp(1.8, 3.4, bevelAmt);
    float invChamferRange = 1.0 / (0.2 - chamferWidth);

    float3 field = notchDistanceField(fieldPos, fieldHalf, topCornerR, bottomCornerR, nSquircle);
    float insidePixels = field.x;
    float2 inwardNormal = field.yz;

    float alpha = saturate(insidePixels + 0.5);

    float distNorm = saturate(insidePixels * invRim);
    float oneMinusDist = 1.0 - distNorm;

    // Press interaction: only evaluated while a pointer is over the notch.
    float2 pointerDisplacement = 0.0;
    float interactionMask = 0.0;
    float interactionEnergy = 0.0;
    float active = saturate(pointerActive);
    float pressed = saturate(pressAmount) * active;

    if (pressed > 0.001)
    {
        float2 pointer01 = saturate(float2(pointerX, pointerY));
        float2 pointerLocal = pointer01 * notchSize - halfSize;
        float2 pointerDelta = localPos - pointerLocal;

        float radiusPixels = max(notchH * 0.70, 1.0);
        float2 interactionScale = float2(max(notchW * 0.35, radiusPixels * 2.0), max(notchH * 0.75, radiusPixels * 1.5));
        float interactionDist = length(pointerDelta / interactionScale);
        float ripplePhase = pressed * 4.71238898;
        float flex = max(flexStrength, 0.0) * lerp(0.5, 3.5, pressed);
        float energyGain = lerp(0.5, 1.0, pressed);
        interactionMask = smoothstep(1.0, 0.0, interactionDist) * active;
        interactionEnergy = interactionMask * energyGain;

        float2 radialFromPointer = safeNormalize(pointerDelta);
        float dimpleSlope = sin(saturate(interactionDist) * 6.2831853 - ripplePhase) * interactionMask;
        pointerDisplacement = radialFromPointer * (flex * dimpleSlope);
        inwardNormal = safeNormalize(inwardNormal - radialFromPointer * (interactionMask * pressed * 0.06));
    }

    // Exponential refraction lens with a meniscus dome at the edge.
    float grazing = oneMinusDist * oneMinusDist;
    float2 bendAxis = -localPos / halfSize;
    float2 displacement = 0.0;
    if (oneMinusDist > 0.0)
    {
        float loss = edgeLoss * exp2(-distNorm * distNorm * decay);
        float ray = 1.0 - loss - grazing * dome;
        float bounded = clamp(ray, 0.02, 1.25);
        float factor = bounded;
        if (abs(fPow - 1.0) >= 0.001)
            factor = pow(bounded, fPow);
        displacement = bendAxis * ((1.0 - factor) * lever * oneMinusDist);

        float distortAmt = clamp(u_glowEdge0, 0.0, 2.0);
        if (distortAmt > 0.001)
        {
            float2 wave = sin(localPos.yx * 0.085 + localPos.xy * 0.045);
            displacement += wave * (distortAmt * 5.0 * grazing);
        }
    }

    float2 sourcePixel = basePixel + displacement + pointerDisplacement;

    float2 outwardNormal = -inwardNormal;
    float chromaAmount = min(max(u_chroma, 0.0) * 2.0, 3.0) * grazing;
    // Footprint of the bent ray in backdrop pixels sizes the dispersion spread.
    float2 footprint = float2(dot(ddx(sourcePixel), inwardNormal), dot(ddy(sourcePixel), inwardNormal));
    float footprintSq = dot(footprint, footprint);
    float spread = 0.25 * sqrt(max(footprintSq - 1.0, 0.0));
    float3 col = sampleTransmission(sourcePixel, bendAxis, spread, chromaAmount, rcpSourceSize);

    // Screen-space reflection of the backdrop across the lip.
    float chamfer = smoothstep(0.0, 1.0, (insidePixels - chamferWidth) * invChamferRange);
    float reflectivity = grazing * reflectScale;
    if (reflectivity > 0.0)
    {
        float mirrorTravel = insidePixels * (2.0 + oneMinusDist) + rimRadius * 0.65;
        float2 reflectedPixel = basePixel + outwardNormal * mirrorTravel;
        float3 reflected = sampleSource(reflectedPixel, rcpSourceSize);
        float3 contrast = saturate(reflected - col);
        float brightReturn = oneMinusDist * reflectPeak * (0.65 + 1.35 * chamfer);
        float3 weight = saturate(lerp(reflectivity, brightReturn, contrast));
        col = lerp(col, reflected, weight);
    }

    // Micro-bevel hairline on the outer edge.
    if (insidePixels < chamferWidth)
    {
        float facing = saturate(dot(outwardNormal, float2(-0.48, -0.88)) * 0.5 + 0.5);
        float glint = chamfer * facing * glintScale;
        col = lerp(col, float3(0.93, 0.96, 1.0), saturate(glint));
    }

    // Touch light and the moving highlight along the rim.
    float touchLightStrength = max(highlightStrength, 0.0);
    if (touchLightStrength > 0.001)
    {
        float rim = 1.0 - smoother01(insidePixels * invLightRim);

        if (rim > 0.0001 || pressed > 0.001)
        {
            float2 lightLocal = float2(lightX, lightY) * notchSize - halfSize;
            float2 lightRay = lightLocal - localPos;
            float2 lightDistanceScale = max(notchSize * float2(0.72, 0.95), float2(1.0, 1.0));
            float2 scaledLightRay = lightRay / lightDistanceScale;
            float facing = max(dot(outwardNormal, lightRay), 0.0);
            float facingSq = saturate(facing * facing / max(dot(lightRay, lightRay), 0.000001));
            float lightFacing4 = facingSq * facingSq;

            float localLightFalloff = 1.0 - smoother01(length(scaledLightRay));

            float specular = lightFacing4 * rim * touchLightStrength * lerp(0.45, 1.0, localLightFalloff) * lerp(0.55, 1.0, pressed);

            if (pressed > 0.001)
            {
                float touchGlow = interactionEnergy * (0.70 + 0.30 * rim) * touchLightStrength * 1.35;
                float3 ambientTouch = saturate(col * 0.70 + float3(0.55, 0.55, 0.55));
                col += touchGlow * (float3(0.08, 0.08, 0.10) + ambientTouch * 0.12);

                float touchSpecular = interactionMask * pressed * 0.60 * touchLightStrength;
                float rimSpecular = lightFacing4 * rim * interactionMask * pressed * 0.80 * touchLightStrength;
                col += (touchSpecular + rimSpecular) * ambientTouch;
            }

            float3 ambientSpill = saturate(col * 1.08 + 0.04);
            col += specular * (float3(0.085, 0.088, 0.095) + ambientSpill * 0.075);
        }
    }

    col = finishGlass(col, localPos + halfSize);
    return float4(col * alpha, alpha);
}

struct VSOut
{
    float4 pos : SV_Position;
};

// One triangle covering the whole target.
VSOut VSMain(uint id : SV_VertexID)
{
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return o;
}

// Glass body, base fill, tint gradient and the crossfade with the default skin.
float4 PSGlass(float4 pos : SV_Position) : SV_Target
{
    float2 sourceSize = float2(srcW, srcH);
    float4 lens = shadeGlass(pos.xy, 1.0 / sourceSize);
    float coverage = lens.a;
    if (coverage <= 0.0)
        return float4(0.0, 0.0, 0.0, 0.0);

    // The body is the lens over the dark base fill (#180B0E12) of GlassBackdropHost.
    float4 glass = lens * hostOpacity;
    float baseAlpha = (24.0 / 255.0) * coverage * hostOpacity;
    float3 baseRgb = float3(11.0, 14.0, 18.0) / 255.0;
    float4 color = glass + float4(baseRgb * baseAlpha, baseAlpha) * (1.0 - glass.a);

    // Tint gradient of GlassTintOverlay: #0CFFFFFF, #06FFFFFF at the middle, #160A0E14 at the bottom.
    float t = saturate((pos.y - offY) / max(notchH, 1.0));
    float4 tintTop = float4(1.0, 1.0, 1.0, 12.0 / 255.0);
    float4 tintMid = float4(1.0, 1.0, 1.0, 6.0 / 255.0);
    float4 tintBottom = float4(10.0 / 255.0, 14.0 / 255.0, 20.0 / 255.0, 22.0 / 255.0);
    float4 tint = t < 0.5 ? lerp(tintTop, tintMid, t * 2.0) : lerp(tintMid, tintBottom, (t - 0.5) * 2.0);
    float tintAlpha = tint.a * tintOpacity * coverage;
    color = float4(tint.rgb * tintAlpha, tintAlpha) + color * (1.0 - tintAlpha);

    return color * skinMix;
}

// Dual-Kawase downsample (5-tap) and tent upsample (8-tap + continuous octave blend).
float4 PSDown(float4 pos : SV_Position) : SV_Target
{
    float2 uv = pos.xy * dstInv;
    float2 d = srcTexel * kawaseOffset;
    float4 sum = backdrop.Sample(linearClamp, uv) * 4.0;
    sum += backdrop.Sample(linearClamp, uv + float2(-d.x, -d.y));
    sum += backdrop.Sample(linearClamp, uv + float2( d.x, -d.y));
    sum += backdrop.Sample(linearClamp, uv + float2(-d.x,  d.y));
    sum += backdrop.Sample(linearClamp, uv + d);
    return sum / 8.0;
}

float4 upSample(float2 uv)
{
    float2 d = srcTexel * kawaseOffset;
    float4 sum = backdrop.Sample(linearClamp, uv + float2(-2.0 * d.x, 0.0));
    sum += backdrop.Sample(linearClamp, uv + float2( 2.0 * d.x, 0.0));
    sum += backdrop.Sample(linearClamp, uv + float2(0.0, -2.0 * d.y));
    sum += backdrop.Sample(linearClamp, uv + float2(0.0,  2.0 * d.y));
    sum += backdrop.Sample(linearClamp, uv + float2(-d.x, -d.y)) * 2.0;
    sum += backdrop.Sample(linearClamp, uv + float2( d.x, -d.y)) * 2.0;
    sum += backdrop.Sample(linearClamp, uv + float2(-d.x,  d.y)) * 2.0;
    sum += backdrop.Sample(linearClamp, uv + d) * 2.0;
    return lerp(detailTex.Sample(linearClamp, uv), sum / 12.0, kawaseBlend);
}

float4 PSUp(float4 pos : SV_Position) : SV_Target
{
    return upSample(pos.xy * dstInv);
}

// The pyramid blurs in linear light, as C# GlassGpu.hlsl does: the capture is linearized on the way in
// and the last upsample converts back to sRGB with a stable sub-LSB dither against banding.
float3 srgbToLinear(float3 c)
{
    return lerp(c / 12.92, pow((c + 0.055) / 1.055, 2.4), step(0.04045, c));
}

float3 linearToSrgb(float3 c)
{
    return lerp(c * 12.92, 1.055 * pow(max(c, 0.0), 1.0 / 2.4) - 0.055, step(0.0031308, c));
}

float4 PSCrop(float4 pos : SV_Position) : SV_Target
{
    return float4(srgbToLinear(backdrop.Sample(linearClamp, pos.xy * dstInv).rgb), 1.0);
}

float4 PSUpResolve(float4 pos : SV_Position) : SV_Target
{
    float3 c = linearToSrgb(upSample(pos.xy * dstInv).rgb);
    float dither = (frac(52.9829189 * frac(dot(pos.xy, float2(0.06711056, 0.00583715)))) - 0.5) / 255.0;
    return float4(saturate(c + dither), 1.0);
}
