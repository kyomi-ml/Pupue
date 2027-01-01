// GPU-only composition in the native media worker. Data from a scene
// controls bounded uniforms, never the source of the shader.
cbuffer Layout : register(b0) {
    float4 scaleCount;
    float4 inputRect;
    float4 safeUV;
    float4 toX[8];
    float4 toY[8];
    float4 limits[8];
    float4 grades[8];
    float4 keys[8];
    float4 opts[8];
    float4 lutMin;
    float4 lutScale;
    float4 flags;
};
Texture2D sourceTexture : register(t0);
Texture2D matteTexture : register(t1);
Texture2D tableTexture : register(t2);
SamplerState bilinearClamp : register(s0);

float4 vertex(uint i : SV_VertexID) : SV_Position {
    float2 v = float2((i << 1) & 2, i & 2);
    return float4(v.x * 2 - 1, 1 - v.y * 2, 0, 1);
}

float maskAlpha(float2 q, float shape) {
    float2 square = abs(q-0.5)*2;
    if (shape == 1) return 1-smoothstep(0.991,1.0,length(square));
    if (shape == 2) return 1-smoothstep(0.188,0.2,length(max(square-0.8,0)));
    if (shape == 3) return 1-smoothstep(0.65,1.0,max(square.x,square.y));
    return 1;
}

float3 lookupColor(float3 src) {
    float n = lutMin.w;
    float3 f = saturate((src-lutMin.xyz)*lutScale.xyz)*(n-1);
    float2 cell = float2(1.0/(n*n),1.0/n);
    float2 xy = (f.rg+0.5)*cell;
    float slice = floor(f.b);
    float3 lo = tableTexture.SampleLevel(bilinearClamp,xy+float2(slice/n,0),0).rgb;
    float3 hi = tableTexture.SampleLevel(bilinearClamp,xy+float2(min(slice+1,n-1)/n,0),0).rgb;
    return lerp(lo,hi,frac(f.b));
}

float4 pixel(float4 pos : SV_Position) : SV_Target {
    float2 p = pos.xy * scaleCount.xy;
    float alpha = scaleCount.w;
    float2 maskUV = p;
    [loop] for (int i = 0; i < (int)scaleCount.z; i++) {
        float3 r = float3(p, 1);
        p = float2(dot(toX[i].xyz, r), dot(toY[i].xyz, r));
        if (any(p < limits[i].xy) || any(p >= limits[i].zw)) discard;
        if (flags.x > 0) {
            maskUV = (p-limits[i].xy)/(limits[i].zw-limits[i].xy);
            alpha *= maskAlpha(maskUV,opts[i].z);
        }
    }
    // Bilinear sampling must not reveal neighbours beyond an explicitly selected area.
    float2 uv = clamp(inputRect.xy + p * inputRect.zw, safeUV.xy, safeUV.zw);
    float4 rgba = sourceTexture.SampleLevel(bilinearClamp, uv, 0);
    if (flags.y>0) {
        float4 m = matteTexture.SampleLevel(bilinearClamp,maskUV,0);
        alpha *= m.a*dot(m.rgb,float3(0.2126,0.7152,0.0722));
    }
    if (flags.x>0) {
        const float3 luma = float3(0.2126,0.7152,0.0722);
        [loop] for (int j=(int)scaleCount.z-1; j>=0; --j) {
            if (opts[j].x>0) {
                float3 key=keys[j].rgb;
                float3 diff=rgba.rgb-key;
                float dist=length(diff-dot(diff,luma)*0.7);
                float show=smoothstep(keys[j].w,keys[j].w+opts[j].x,dist);
                alpha*=show;
                float3 chroma=key-dot(key,luma);
                float k=max(0.0,dot(rgba.rgb-dot(rgba.rgb,luma),chroma))/max(0.0001,dot(chroma,chroma));
                rgba.rgb-=opts[j].y*k*chroma*(1-saturate((dist-keys[j].w)*1.25));
            }
            if (j==(int)scaleCount.z-1 && flags.z>0) {
                rgba.rgb=lerp(rgba.rgb,lookupColor(rgba.rgb),flags.z);
            }
            float4 g=grades[j];
            rgba.rgb=(rgba.rgb-0.5)*(1+g.y)+0.5+g.x+float3(g.w,0,-g.w);
            rgba.rgb=lerp(dot(rgba.rgb,luma),rgba.rgb,1+g.z);
        }
    }
    rgba.a = lerp(rgba.a, 1.0, toX[0].w) * alpha;
    return rgba;
}

// WGC supplies linear scRGB on an HDR output. Keep midtones linear and
// reserve a shoulder above 0.6 for highlights. A shared scale per pixel
// preserves the hue of colours inside the SDR gamut.
float4 toneMap(float4 position : SV_Position) : SV_Target {
    float4 value = sourceTexture.Load(int3(position.xy, 0));
    float3 c = clamp(value.rgb, 0, 125);
    float peak = max(c.r, max(c.g, c.b));
    if (peak > 0.6) {
        float hi = peak - 0.6;
        c *= (0.6 + 0.4 * hi / (hi + 0.4)) / peak;
    }
    float3 encoded = lerp(12.92 * c, 1.055 * pow(c, 1.0 / 2.4) - 0.055,
                          step(0.0031308, c));
    return float4(saturate(encoded), saturate(value.a));
}

// ITU-R BT.2100 PQ. In WGC's linear scRGB, 1.0 corresponds to 80 cd/m².
// Convert to Rec.2020 before clipping to keep wide-gamut negative channels.
float4 pq2020(float4 position : SV_Position) : SV_Target {
    float3 rgb = sourceTexture.Load(int3(position.xy, 0)).rgb;
    float3 wide = mul(float3x3(0.627404, 0.329283, 0.043313,
                               0.069097, 0.919540, 0.011363,
                               0.016391, 0.088013, 0.895596), rgb);
    float3 p = pow(saturate(wide * 0.008), 2610.0/16384.0);
    float3 pq = pow((3424.0/4096.0 + (2413.0/128.0)*p) /
                    (1.0 + (2392.0/128.0)*p), 2523.0/32.0);
    return float4(saturate(pq), 1.0);
}

// For adapters whose video processor lacks PQ RGB10 -> P010 conversion.
// Each pass writes the upper ten bits of one integer render-target plane.
cbuffer PqMapping : register(b1) {
    float4 pqDest;   // XY origin and WH in luma pixels
    float4 pqCrop;   // normalized input rectangle
    float4 pqBounds; // first and last permitted texel centres
};
float3 pqAt(float2 pixel) {
    float2 pos = (pixel-pqDest.xy)/pqDest.zw;
    float2 uv = clamp(pqCrop.xy+pos*pqCrop.zw, pqBounds.xy, pqBounds.zw);
    return sourceTexture.SampleLevel(bilinearClamp, uv, 0).rgb;
}
bool pqOutside(float2 p) {
    return any(p < pqDest.xy) || any(p >= pqDest.xy+pqDest.zw);
}
float pqY(float3 c) {
    return dot(c, float3(0.2627, 0.6780, 0.0593));
}
uint p010Luma(float4 position : SV_Position) : SV_Target {
    if (pqOutside(position.xy)) return 64u << 6;
    float y = pqY(pqAt(position.xy));
    return (uint)round(64.0 + 876.0*saturate(y)) << 6;
}
uint2 p010Chroma(float4 position : SV_Position) : SV_Target {
    // Left-sited 4:2:0. Centre vertically between rows and use a
    // symmetric horizontal filter around the left luma sample.
    float2 p = position.xy*2.0 - float2(0.5, 0);
    if (pqOutside(p)) return uint2(512u, 512u) << 6;
    float3 c = (pqAt(p-float2(1,0)) + 2.0*pqAt(p) + pqAt(p+float2(1,0))) * 0.25;
    float2 uv = (c.br-pqY(c)) / float2(1.8814, 1.4746);
    return (uint2)round(clamp(512.0+896.0*uv, 64.0, 960.0)) << 6;
}
